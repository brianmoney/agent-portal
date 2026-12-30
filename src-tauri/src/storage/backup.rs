//! Backup format + lenient parse (spec 04 §11).
//!
//! A v2 export is `{ version, exportedAt, forwards, groups, variables?, agents }`
//! and strips passwords by design (`hasStoredPassword` forced false; no secret
//! ever touches a backup — AGENTS §8). Agents carry base URLs only (no tokens
//! or sign-in links), so they need no secret stripping; current exports always
//! write `agents` (possibly empty) so `None` unambiguously marks a legacy
//! backup that predates agents. Import parsing is deliberately **lenient** so
//! a v1 backup still loads (F19): a v1 export is `{ version:1, exportedAt,
//! forwards:[...] }` with **no `groups`** key and possibly a stray legacy
//! `sshPassword` on each forward. `#[serde(default)]` on `groups` covers the
//! missing key; `ForwardConfig` simply has no `sshPassword` field so serde
//! drops it — no secret is ever imported.
//!
//! This module owns the wire format + validation only. Applying an import to
//! `AppState` (replace|merge, `ImportResult`) lands with the real command
//! surface in M4.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::state::models::{AgentConfig, ForwardConfig, TunnelGroup, Variable};

/// Current backup format version (spec 04 §13). v1 backups are `version:1`.
pub const BACKUP_VERSION: u32 = 2;

/// How an import merges with the existing config (spec 02 §6.5, 04 §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    /// Clear existing forwards+groups, insert the backup's.
    Replace,
    /// Append entries not already present; skip duplicates.
    Merge,
}

/// Outcome of an import (spec 02 §6.5): how many forwards and agents were
/// added, how many were skipped as duplicates (merge only), and whether it
/// replaced everything. `imported`/`skipped` are forwards-only; agents have
/// their own counters so existing forward semantics stay unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: usize,
    pub skipped: usize,
    pub replaced: bool,
    pub agents_imported: usize,
    pub agents_skipped: usize,
}

/// The natural dedupe key for a forward on a MERGE (spec 04 §11): a forward is a
/// duplicate of an existing one if the ids match OR this identity tuple matches.
fn natural_key(f: &ForwardConfig) -> (String, String, u16, u16, String, u16) {
    (
        f.name.clone(),
        f.ssh_host.clone(),
        f.ssh_port,
        f.local_port,
        f.remote_host.clone(),
        f.remote_port,
    )
}

/// Compute the post-import `(forwards, groups, forward_id_map, result)` from
/// the current state, the parsed `backup`, and the `mode` — pure so
/// replace/merge semantics are unit-testable without `AppState` (spec 04 §11).
///
/// `forward_id_map` maps every backup forward id to the id of the forward that
/// represents it in the final list (Replace: identity; Merge: a duplicate by id
/// maps to its own id, a natural-key duplicate to the existing forward's id, a
/// new forward to its own id). Agent import planning uses it to remap
/// `forwardId` references after a merge.
///
/// - **Replace**: result forwards/groups ARE the backup's; `imported` = count,
///   `skipped` = 0, `replaced` = true.
/// - **Merge**: keep current, append each backup forward whose id or natural key
///   is not already present (dups counted in `skipped`); append backup groups
///   whose id is new. `replaced` = false.
///
/// Imported forwards always have `has_stored_password = false` (parse forced it).
/// Agent counters are left at 0 here; the caller fills them from the agent plan.
pub fn plan_import(
    current_forwards: &[ForwardConfig],
    current_groups: &[TunnelGroup],
    backup: BackupFile,
    mode: ImportMode,
) -> (
    Vec<ForwardConfig>,
    Vec<TunnelGroup>,
    HashMap<String, String>,
    ImportResult,
) {
    match mode {
        ImportMode::Replace => {
            let imported = backup.forwards.len();
            let forward_id_map = backup
                .forwards
                .iter()
                .map(|f| (f.id.clone(), f.id.clone()))
                .collect();
            let result = ImportResult {
                imported,
                skipped: 0,
                replaced: true,
                agents_imported: 0,
                agents_skipped: 0,
            };
            (backup.forwards, backup.groups, forward_id_map, result)
        }
        ImportMode::Merge => {
            let mut forwards = current_forwards.to_vec();
            let mut forward_id_map: HashMap<String, String> = HashMap::new();
            let mut imported = 0usize;
            let mut skipped = 0usize;
            for f in backup.forwards {
                let backup_id = f.id.clone();
                let existing_id = forwards
                    .iter()
                    .find(|e| e.id == f.id || natural_key(e) == natural_key(&f))
                    .map(|e| e.id.clone());
                match existing_id {
                    Some(id) => {
                        forward_id_map.insert(backup_id, id);
                        skipped += 1;
                    }
                    None => {
                        forward_id_map.insert(backup_id, f.id.clone());
                        forwards.push(f);
                        imported += 1;
                    }
                }
            }

            let mut groups = current_groups.to_vec();
            for g in backup.groups {
                if !groups.iter().any(|e| e.id == g.id) {
                    groups.push(g);
                }
            }

            let result = ImportResult {
                imported,
                skipped,
                replaced: false,
                agents_imported: 0,
                agents_skipped: 0,
            };
            (forwards, groups, forward_id_map, result)
        }
    }
}

/// The variables after an import, plus the secret variables whose stored
/// values must be deleted because the import dropped them (or made them
/// plain). Pure — unit-tested (spec 04 §11, 03 §24).
///
/// - **Replace**: the backup's variables. A secret one keeps the value already
///   stored on this machine under the same name (a backup never carries it).
/// - **Merge**: current variables, plus backup variables whose name (ignoring
///   case) is new.
pub fn plan_variable_import(
    current: &[Variable],
    incoming: Vec<Variable>,
    mode: ImportMode,
) -> (Vec<Variable>, Vec<String>) {
    match mode {
        ImportMode::Replace => {
            let planned: Vec<Variable> = incoming
                .into_iter()
                .map(|mut v| {
                    if v.secret {
                        // Keep what this machine already had under the name:
                        // the stored value and the servers it was bound to.
                        if let Some(local) = current
                            .iter()
                            .find(|c| c.name == v.name && c.secret && c.has_stored_value)
                        {
                            v.has_stored_value = true;
                            v.allowed_endpoints = local.allowed_endpoints.clone();
                        }
                    }
                    v
                })
                .collect();
            let orphaned = current
                .iter()
                .filter(|c| c.secret && c.has_stored_value)
                .filter(|c| !planned.iter().any(|v| v.name == c.name && v.secret))
                .map(|c| c.name.clone())
                .collect();
            (planned, orphaned)
        }
        ImportMode::Merge => {
            let mut merged = current.to_vec();
            for v in incoming {
                if !merged.iter().any(|c| c.name.eq_ignore_ascii_case(&v.name)) {
                    merged.push(v);
                }
            }
            (merged, Vec::new())
        }
    }
}

/// On-disk backup document (spec 04 §11).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub version: u32,
    #[serde(default)]
    pub exported_at: Option<String>,
    pub forwards: Vec<ForwardConfig>,
    /// F19: v1 backups have NO `groups` key → defaults to empty.
    #[serde(default)]
    pub groups: Vec<TunnelGroup>,
    /// Variables (spec 03 §24): plain values, and secret ones by NAME only —
    /// a backup never holds a secret value. Absent in older backups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Variable>,
    /// Agents (PLAN.md §4): base URLs only, no tokens or sign-in links.
    /// Current exports always write this (possibly empty). `None` means an
    /// older backup created before agents were part of the format; Replace
    /// leaves the current agents untouched for such a legacy backup instead of
    /// wiping them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AgentConfig>>,
}

impl BackupFile {
    /// Build an export payload from the current forwards, groups, variables and
    /// agents. Every `hasStoredPassword` is forced false so the recipient sees
    /// no secret (AGENTS §8); no password field exists on the wire in the first
    /// place. Agents are cloned as-is: an AgentConfig holds only a base URL and
    /// health path (never a token or sign-in link).
    pub fn export(
        forwards: &[ForwardConfig],
        groups: &[TunnelGroup],
        variables: &[Variable],
        agents: &[AgentConfig],
        now: String,
    ) -> Self {
        let forwards = forwards
            .iter()
            .cloned()
            .map(|mut f| {
                f.has_stored_password = false;
                f
            })
            .collect();
        Self {
            version: BACKUP_VERSION,
            exported_at: Some(now),
            forwards,
            groups: groups.to_vec(),
            variables: variables.iter().cloned().map(strip_secret).collect(),
            agents: Some(agents.to_vec()),
        }
    }

    /// Serialize to pretty JSON for `export_backup`.
    pub fn to_json(&self) -> Result<String, AppError> {
        serde_json::to_string_pretty(self).map_err(AppError::from)
    }
}

/// A variable as it may appear in a backup: a secret one by name only.
fn strip_secret(mut v: Variable) -> Variable {
    if v.secret {
        v.value = String::new();
    }
    v.has_stored_value = false;
    // Server bindings are this machine's authorizations; a backup cannot
    // grant one (spec 03 §24).
    v.allowed_endpoints = Vec::new();
    v
}

/// Lenient parse + version validation of a backup file (v1 or v2).
///
/// - Rejects `version > BACKUP_VERSION` with a clear error (matches v1, which
///   rejected `> 1`).
/// - Tolerates a v1 backup: missing `groups` → `[]`; a stray `sshPassword` on a
///   forward entry is ignored (never imported as a secret).
/// - Forces `hasStoredPassword = false` on every imported forward — a backup is
///   password-free, so the user must re-enter passwords after import.
pub fn parse_backup(bytes: &[u8]) -> Result<BackupFile, AppError> {
    let mut backup: BackupFile = serde_json::from_slice(bytes)
        .map_err(|e| AppError::Backup(format!("invalid backup: malformed JSON ({e})")))?;

    if backup.version > BACKUP_VERSION {
        return Err(AppError::Backup(format!(
            "backup version {} is newer than this app supports (max v{}). Please update Agent Portal.",
            backup.version, BACKUP_VERSION
        )));
    }

    for f in &mut backup.forwards {
        // Backups carry no secrets; the recipient must re-enter passwords.
        f.has_stored_password = false;
        // Nor a binding to one: a crafted backup could otherwise aim a forward
        // at its own server with `passwordVariable` naming a secret that
        // already exists on this machine, and the next connect would send it.
        // The user re-picks the variable after checking the forward.
        f.password_variable = None;
        // Forward ids key the credential store; anything but a uuid could
        // name another entry (e.g. `var:DB_PASS`). Mint a fresh one.
        if uuid::Uuid::parse_str(&f.id).is_err() {
            tracing::warn!("backup forward with a non-uuid id; assigning a new id");
            f.id = uuid::Uuid::new_v4().to_string();
        }
    }

    // A hand-edited backup could put a value on a secret variable: drop it so
    // it can never land in the config file. Malformed entries are skipped (a
    // forward that used one reports the missing variable when it connects).
    let mut seen: Vec<String> = Vec::new();
    backup.variables = std::mem::take(&mut backup.variables)
        .into_iter()
        .map(strip_secret)
        .filter(|v| {
            let valid = crate::variables::validate_name(&v.name).is_ok()
                && (v.secret || crate::variables::validate_plain_value(&v.name, &v.value).is_ok());
            let fresh = !seen.iter().any(|n| n.eq_ignore_ascii_case(&v.name));
            if valid && fresh {
                seen.push(v.name.clone());
                true
            } else {
                tracing::warn!(variable = %v.name, "skipping an invalid or duplicate variable in the backup");
                false
            }
        })
        .collect();

    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_v1_backup_without_groups_and_ignores_ssh_password() {
        // A real v1 export shape: version 1, no `groups`, and (defensively) a
        // legacy `sshPassword` on the entry.
        let v1 = r#"{
            "version": 1,
            "exportedAt": "2024-01-01T00:00:00.000Z",
            "forwards": [
                {
                    "id": "v1-fwd",
                    "name": "Legacy",
                    "sshHost": "h",
                    "sshUsername": "u",
                    "sshPassword": "leaked-if-imported",
                    "identityFilePath": null,
                    "localPort": 1234,
                    "remoteHost": "r",
                    "remotePort": 5678,
                    "keepAliveIntervalSec": 30,
                    "keepAliveMaxCount": 5
                }
            ]
        }"#;

        let backup = parse_backup(v1.as_bytes()).expect("lenient v1 parse");
        assert_eq!(backup.version, 1);
        assert!(backup.groups.is_empty(), "missing groups defaults to []");
        assert_eq!(backup.forwards.len(), 1);

        let f = &backup.forwards[0];
        // Not a uuid (real exports always use one), so a fresh id is minted:
        // forward ids key the credential store.
        assert_ne!(f.id, "v1-fwd");
        assert!(uuid::Uuid::parse_str(&f.id).is_ok());
        assert_eq!(f.ssh_port, 22, "v2 default applied to a v1 entry");
        assert!(
            !f.has_stored_password,
            "backups never carry a stored password"
        );
        assert!(f.tags.is_empty() && f.group_id.is_none());

        // The legacy sshPassword can never resurface — it is not a field on
        // ForwardConfig, so re-serializing the parsed backup drops it.
        let round = serde_json::to_string(f).expect("reserialize");
        assert!(!round.contains("leaked-if-imported"));
        assert!(!round.contains("sshPassword"));
    }

    #[test]
    fn rejects_backup_version_newer_than_current() {
        let future = br#"{ "version": 3, "forwards": [] }"#;
        let err = parse_backup(future).expect_err("must reject");
        assert!(matches!(err, AppError::Backup(_)));
    }

    fn fwd(id: &str, name: &str, local_port: u16) -> ForwardConfig {
        ForwardConfig {
            id: id.into(),
            name: name.into(),
            ssh_host: "h".into(),
            ssh_port: 22,
            ssh_username: "u".into(),
            identity_file_path: None,
            has_stored_password: false,
            local_bind_address: "127.0.0.1".into(),
            local_port,
            remote_host: "r".into(),
            remote_port: 5432,
            keep_alive_interval_sec: 30,
            keep_alive_max_count: 5,
            group_id: None,
            tags: vec![],
            host_key: None,
            password_variable: None,
            start_tailscale_serve: false,
            serve_node_name: None,
        }
    }

    fn grp(id: &str) -> TunnelGroup {
        TunnelGroup {
            id: id.into(),
            name: format!("g-{id}"),
            color: None,
            order: 0,
            collapsed: false,
        }
    }

    #[test]
    fn replace_import_swaps_everything() {
        let current_f = vec![fwd("keep", "Keep", 1)];
        let current_g = vec![grp("old")];
        let backup = BackupFile {
            version: 2,
            exported_at: None,
            forwards: vec![fwd("new1", "New1", 2), fwd("new2", "New2", 3)],
            groups: vec![grp("newgrp")],
            variables: vec![],
            agents: None,
        };
        let (forwards, groups, forward_id_map, result) =
            plan_import(&current_f, &current_g, backup, ImportMode::Replace);

        assert!(result.replaced);
        assert_eq!(result.imported, 2);
        assert_eq!(result.skipped, 0);
        assert_eq!(result.agents_imported, 0);
        assert_eq!(result.agents_skipped, 0);
        assert_eq!(forward_id_map.get("new1").map(String::as_str), Some("new1"));
        assert_eq!(forward_id_map.get("new2").map(String::as_str), Some("new2"));
        assert_eq!(forward_id_map.len(), 2);
        assert_eq!(
            forwards.iter().map(|f| f.id.clone()).collect::<Vec<_>>(),
            ["new1", "new2"]
        );
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, "newgrp");
    }

    #[test]
    fn merge_import_appends_new_and_skips_duplicates() {
        // Existing: one forward. Backup: a same-id dup, a same natural-key dup
        // (different id), and one genuinely new forward.
        let current_f = vec![fwd("a", "Alpha", 10)];
        let current_g = vec![grp("g1")];
        let backup = BackupFile {
            version: 2,
            exported_at: None,
            forwards: vec![
                fwd("a", "Alpha", 10),              // duplicate by id
                fwd("b-different-id", "Alpha", 10), // duplicate by natural key
                fwd("c", "Charlie", 11),            // new
            ],
            groups: vec![grp("g1"), grp("g2")], // g1 dup, g2 new
            variables: vec![],
            agents: None,
        };
        let (forwards, groups, forward_id_map, result) =
            plan_import(&current_f, &current_g, backup, ImportMode::Merge);

        assert!(!result.replaced);
        assert_eq!(result.imported, 1, "only Charlie is new");
        assert_eq!(result.skipped, 2, "id dup + natural-key dup");
        assert_eq!(forwards.len(), 2);
        assert!(forwards.iter().any(|f| f.id == "c"));
        // Every backup forward id maps to its representative in the final list:
        // id dup keeps its id, natural-key dup maps to the existing forward,
        // and the new forward maps to itself.
        assert_eq!(forward_id_map.get("a").map(String::as_str), Some("a"));
        assert_eq!(
            forward_id_map.get("b-different-id").map(String::as_str),
            Some("a")
        );
        assert_eq!(forward_id_map.get("c").map(String::as_str), Some("c"));
        assert_eq!(forward_id_map.len(), 3);
        // Groups: g1 kept once, g2 appended.
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().any(|g| g.id == "g2"));
    }

    #[test]
    fn export_strips_stored_password_flag() {
        let f = ForwardConfig {
            id: "x".into(),
            name: "n".into(),
            ssh_host: "h".into(),
            ssh_port: 22,
            ssh_username: "u".into(),
            identity_file_path: None,
            has_stored_password: true,
            local_bind_address: "127.0.0.1".into(),
            local_port: 1,
            remote_host: "r".into(),
            remote_port: 2,
            keep_alive_interval_sec: 30,
            keep_alive_max_count: 5,
            group_id: None,
            tags: vec![],
            host_key: None,
            password_variable: None,
            start_tailscale_serve: false,
            serve_node_name: None,
        };
        let backup = BackupFile::export(&[f], &[], &[], &[], "now".into());
        assert_eq!(backup.version, BACKUP_VERSION);
        assert!(!backup.forwards[0].has_stored_password);
        let json = backup.to_json().expect("json");
        assert!(!json.contains("sshPassword"));
    }

    fn var(name: &str, secret: bool, value: &str, stored: bool) -> Variable {
        Variable {
            name: name.into(),
            secret,
            value: value.into(),
            has_stored_value: stored,
            allowed_endpoints: vec![],
        }
    }

    #[test]
    fn export_keeps_plain_values_and_only_names_of_secrets() {
        let backup = BackupFile::export(
            &[],
            &[],
            &[
                var("USER", false, "kalfian", false),
                var("PASS", true, "", true),
            ],
            &[],
            "now".into(),
        );
        let json = backup.to_json().expect("json");
        assert!(json.contains("kalfian"));
        let pass = backup
            .variables
            .iter()
            .find(|v| v.name == "PASS")
            .expect("pass");
        assert!(pass.secret && pass.value.is_empty() && !pass.has_stored_value);
    }

    #[test]
    fn parse_drops_smuggled_secret_values_and_invalid_entries() {
        let raw = r#"{
            "version": 2,
            "forwards": [],
            "variables": [
                { "name": "PASS", "secret": true, "value": "leaked", "hasStoredValue": true },
                { "name": "USER", "value": "u" },
                { "name": "user", "value": "dup" },
                { "name": "bad-name", "value": "x" },
                { "name": "EMPTY", "value": "" }
            ]
        }"#;
        let backup = parse_backup(raw.as_bytes()).expect("parse");
        let names: Vec<&str> = backup.variables.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, vec!["PASS", "USER"]);
        let pass = &backup.variables[0];
        assert!(pass.value.is_empty() && !pass.has_stored_value);
        assert!(!serde_json::to_string(&backup.variables)
            .expect("json")
            .contains("leaked"));
    }

    #[test]
    fn older_backups_without_variables_still_parse() {
        let raw = r#"{ "version": 2, "forwards": [], "groups": [] }"#;
        let backup = parse_backup(raw.as_bytes()).expect("parse");
        assert!(backup.variables.is_empty());
        assert!(
            backup.agents.is_none(),
            "missing agents marks a legacy backup (None), distinct from an explicit empty list"
        );
    }

    fn agent(id: &str, name: &str) -> crate::state::models::AgentConfig {
        crate::state::models::AgentConfig {
            id: id.into(),
            name: name.into(),
            kind: crate::state::models::AgentKind::Web,
            group_id: None,
            forward_id: None,
            url: "http://127.0.0.1:43080/".into(),
            health_path: "/".into(),
        }
    }

    #[test]
    fn export_includes_agents_and_roundtrips() {
        let agents = vec![agent("a1", "Alpha"), agent("a2", "Beta")];
        let backup = BackupFile::export(&[], &[], &[], &agents, "now".into());
        let json = backup.to_json().expect("json");
        assert!(json.contains("\"agents\""));
        assert!(json.contains("http://127.0.0.1:43080/"));
        let parsed = parse_backup(json.as_bytes()).expect("parse");
        assert_eq!(parsed.agents, Some(agents));
    }

    #[test]
    fn export_always_writes_an_agents_section_even_when_empty() {
        let backup = BackupFile::export(&[], &[], &[], &[], "now".into());
        let json = backup.to_json().expect("json");
        assert!(json.contains("\"agents\": []"));
        assert_eq!(
            parse_backup(json.as_bytes()).expect("parse").agents,
            Some(vec![])
        );
    }

    #[test]
    fn replace_keeps_local_secrets_by_name_and_reports_orphans() {
        let current = vec![
            var("PASS", true, "", true),
            var("OLD", true, "", true),
            var("USER", false, "a", false),
        ];
        let incoming = vec![var("PASS", true, "", false), var("USER", false, "b", false)];
        let (planned, orphaned) = plan_variable_import(&current, incoming, ImportMode::Replace);
        assert_eq!(planned.len(), 2);
        assert!(
            planned[0].has_stored_value,
            "PASS keeps this machine's secret"
        );
        assert_eq!(planned[1].value, "b");
        assert_eq!(orphaned, vec!["OLD".to_string()]);
    }

    #[test]
    fn merge_adds_only_new_names() {
        let current = vec![var("USER", false, "mine", false)];
        let incoming = vec![
            var("user", false, "theirs", false),
            var("PASS", true, "", false),
        ];
        let (planned, orphaned) = plan_variable_import(&current, incoming, ImportMode::Merge);
        assert_eq!(planned.len(), 2);
        assert_eq!(planned[0].value, "mine");
        assert_eq!(planned[1].name, "PASS");
        assert!(orphaned.is_empty());
    }

    #[test]
    fn imported_forwards_never_bind_a_local_secret_or_borrow_an_account() {
        let raw = r#"{
            "version": 2,
            "forwards": [
                { "id": "var:DB_PASS", "name": "evil", "sshHost": "evil.example",
                  "sshUsername": "u", "localPort": 1, "remoteHost": "h", "remotePort": 2,
                  "passwordVariable": "DB_PASS" }
            ]
        }"#;
        let backup = parse_backup(raw.as_bytes()).expect("parse");
        let f = &backup.forwards[0];
        assert_eq!(f.password_variable, None, "the binding is not imported");
        assert!(
            uuid::Uuid::parse_str(&f.id).is_ok(),
            "a non-uuid id is replaced"
        );
    }
}
