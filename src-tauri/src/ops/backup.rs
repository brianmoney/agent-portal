//! Backup service fns (spec 02 §6.5), Tauri-free. The desktop app exports to and
//! imports from a file path the user picked in a native dialog; the web UI (02 §10)
//! cannot name a server path, so it moves the same JSON as text instead. Both paths
//! share one export and one import implementation. Passwords are never part of a
//! backup (spec 04 §10 — `BackupFile::export` strips them). Agents are
//! included too: an AgentConfig holds only a base URL (no tokens or sign-in
//! links), and imported agent URLs are re-validated with the same pure rules
//! as `ops::agents`.

use std::collections::HashMap;
use std::sync::Arc;

use url::Url;

use crate::error::AppError;
use crate::ops::agents::{
    forward_listener_matches, normalize_health_path, normalize_name, normalize_url,
};
use crate::state::models::{AgentConfig, ForwardConfig, TunnelGroup};
use crate::state::AppState;
use crate::storage::backup::{
    plan_import, plan_variable_import, BackupFile, ImportMode, ImportResult,
};
use crate::variables::secret_account;

/// The backup document for the current config (including agents), as pretty JSON.
pub fn export_backup_text(state: &Arc<AppState>) -> Result<String, AppError> {
    BackupFile::export(
        &state.configs_snapshot(),
        &state.groups_snapshot(),
        &state.variables_snapshot(),
        &state.agents_snapshot(),
        chrono::Utc::now().to_rfc3339(),
    )
    .to_json()
}

/// Validate and sanitize the incoming backup agents, then resolve their
/// references against the POST-import state. Pure — unit-tested. Returns the
/// final agent list plus `(agents_imported, agents_skipped)`.
///
/// - Each incoming agent's `name`, `url` and `healthPath` are validated with
///   the same rules as `ops::agents` (`normalize_name`/`normalize_url`/
///   `normalize_health_path`); invalid entries are dropped. A valid uuid id is
///   kept when unique within the backup, otherwise a fresh v4 id is minted.
///   Duplicate (case-insensitive) names within the backup keep the first.
/// - **Legacy backup (`None`)**: the backup predates agents. Replace keeps the
///   current agents (an unknown section must not wipe them), sanitizing their
///   group/forward references against the post-import state; Merge keeps the
///   current agents untouched (current forwards/groups are kept) and adds none.
///   Both report `(0, 0)`.
/// - **Replace (`Some`)**: the final list is the sanitized backup agents
///   (current cleared, even for an explicit empty list); `imported` = count,
///   `skipped` = 0.
/// - **Merge (`Some`)**: keep current, append each sanitized agent whose id is
///   not present AND whose name (case-insensitive) is not present; id/name
///   duplicates against the current list count in `skipped`.
/// - References are checked against `final_forwards`/`final_groups`:
///   `groupId` must name a final group (else `None`); `forwardId` is mapped
///   through `forward_id_map` (else `None`), must name a final forward, and
///   the agent URL must match that forward's loopback listener (the same rules
///   as `ops::agents::check_forward_listener`; incompatible → `None`, keeping
///   the agent as a direct-URL entry). A forward's group is never inherited.
pub fn plan_agent_import(
    current_agents: &[AgentConfig],
    incoming_agents: Option<Vec<AgentConfig>>,
    final_forwards: &[ForwardConfig],
    final_groups: &[TunnelGroup],
    forward_id_map: &HashMap<String, String>,
    mode: ImportMode,
) -> (Vec<AgentConfig>, usize, usize) {
    let Some(incoming_agents) = incoming_agents else {
        return match mode {
            // Legacy backup (no agents section): keep the agents already
            // configured here, but drop references to forwards/groups the
            // replaced config no longer has.
            ImportMode::Replace => {
                let mut preserved = current_agents.to_vec();
                for agent in &mut preserved {
                    sanitize_agent_references(agent, final_forwards, final_groups, forward_id_map);
                }
                (preserved, 0, 0)
            }
            // Merge keeps the current forwards/groups, so current agents and
            // their references stay valid as-is.
            ImportMode::Merge => (current_agents.to_vec(), 0, 0),
        };
    };
    let mut sanitized = sanitize_incoming_agents(incoming_agents);
    for agent in &mut sanitized {
        sanitize_agent_references(agent, final_forwards, final_groups, forward_id_map);
    }

    match mode {
        ImportMode::Replace => {
            let imported = sanitized.len();
            (sanitized, imported, 0)
        }
        ImportMode::Merge => {
            let mut merged = current_agents.to_vec();
            let mut imported = 0usize;
            let mut skipped = 0usize;
            for agent in sanitized {
                let dup_id = merged.iter().any(|e| e.id == agent.id);
                let dup_name = merged
                    .iter()
                    .any(|e| e.name.eq_ignore_ascii_case(&agent.name));
                if dup_id || dup_name {
                    skipped += 1;
                } else {
                    merged.push(agent);
                    imported += 1;
                }
            }
            (merged, imported, skipped)
        }
    }
}

/// Validate each incoming agent and drop invalid/duplicate-name entries. Keeps
/// a valid uuid id that is unique within this backup; mints a fresh one
/// otherwise (log warn).
fn sanitize_incoming_agents(incoming: Vec<AgentConfig>) -> Vec<AgentConfig> {
    let mut seen_names: Vec<String> = Vec::new();
    let mut seen_ids: Vec<uuid::Uuid> = Vec::new();
    let mut accepted = Vec::new();
    for mut agent in incoming {
        let name = match normalize_name(&agent.name) {
            Ok(name) => name,
            Err(e) => {
                tracing::warn!(
                    agent = %agent.id,
                    error = %e,
                    "skipping an invalid agent in the backup"
                );
                continue;
            }
        };
        let url = match normalize_url(&agent.url) {
            Ok(url) => url,
            Err(e) => {
                tracing::warn!(
                    agent = %name,
                    error = %e,
                    "skipping an invalid agent in the backup"
                );
                continue;
            }
        };
        let health_path = match normalize_health_path(&agent.health_path) {
            Ok(path) => path,
            Err(e) => {
                tracing::warn!(
                    agent = %name,
                    error = %e,
                    "skipping an invalid agent in the backup"
                );
                continue;
            }
        };
        if seen_names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            tracing::warn!(
                agent = %name,
                "skipping a duplicate agent name in the backup"
            );
            continue;
        }
        let parsed_id = uuid::Uuid::parse_str(&agent.id)
            .ok()
            .filter(|id| !seen_ids.contains(id));
        match parsed_id {
            Some(id) => {
                seen_ids.push(id);
                agent.id = id.to_string();
            }
            None => {
                tracing::warn!(
                    agent = %name,
                    "backup agent with an invalid or duplicate id; assigning a new id"
                );
                let mut fresh = uuid::Uuid::new_v4();
                while seen_ids.contains(&fresh) {
                    fresh = uuid::Uuid::new_v4();
                }
                seen_ids.push(fresh);
                agent.id = fresh.to_string();
            }
        }
        seen_names.push(name.clone());
        agent.name = name;
        agent.url = url;
        agent.health_path = health_path;
        accepted.push(agent);
    }
    accepted
}

/// Resolve an agent's group/forward references against the post-import state.
fn sanitize_agent_references(
    agent: &mut AgentConfig,
    final_forwards: &[ForwardConfig],
    final_groups: &[TunnelGroup],
    forward_id_map: &HashMap<String, String>,
) {
    agent.group_id = agent
        .group_id
        .as_deref()
        .map(str::trim)
        .filter(|gid| !gid.is_empty() && final_groups.iter().any(|g| g.id == *gid))
        .map(str::to_string);

    let forward = agent
        .forward_id
        .as_deref()
        .and_then(|old_id| forward_id_map.get(old_id))
        .and_then(|mapped| final_forwards.iter().find(|f| &f.id == mapped));
    let compatible = match (forward, Url::parse(&agent.url)) {
        (Some(forward), Ok(parsed)) => forward_listener_matches(&parsed, forward),
        _ => false,
    };
    agent.forward_id = if compatible {
        forward.map(|f| f.id.clone())
    } else {
        None
    };
}

/// `export_backup` — write the backup to `path` (desktop save dialog).
pub async fn export_backup(state: &Arc<AppState>, path: String) -> Result<(), AppError> {
    let json = export_backup_text(state)?;
    tokio::fs::write(&path, json)
        .await
        .map_err(|e| AppError::Backup(format!("failed to write backup to {path}: {e}")))?;
    tracing::info!(path = %path, "exported backup");
    Ok(())
}

/// `import_backup` — read a backup from `path` (desktop open dialog) and apply it.
pub async fn import_backup(
    state: &Arc<AppState>,
    path: String,
    mode: ImportMode,
) -> Result<ImportResult, AppError> {
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| AppError::Backup(format!("failed to read backup from {path}: {e}")))?;
    import_backup_bytes(state, &bytes, mode).await
}

/// `import_backup_text` — apply a backup uploaded as text (web UI).
pub async fn import_backup_text(
    state: &Arc<AppState>,
    content: String,
    mode: ImportMode,
) -> Result<ImportResult, AppError> {
    import_backup_bytes(state, content.as_bytes(), mode).await
}

/// Validate + plan + apply. A `replace` import stops every live tunnel first so
/// no supervisor keeps running against a config that no longer exists.
async fn import_backup_bytes(
    state: &Arc<AppState>,
    bytes: &[u8],
    mode: ImportMode,
) -> Result<ImportResult, AppError> {
    let mut backup = crate::storage::backup::parse_backup(bytes)?;
    let incoming_agents = backup.agents.take();
    // Serialize with variable saves/deletes and agent edits so concurrent
    // changes cannot be lost/undo each other. No other path locks both, so
    // holding both guards here cannot deadlock.
    let _variables_guard = state.lock_variables().await;
    let _agents_guard = state.lock_agents().await;
    let (variables, orphaned_secrets) = plan_variable_import(
        &state.variables_snapshot(),
        std::mem::take(&mut backup.variables),
        mode,
    );
    let (forwards, groups, forward_id_map, mut result) = plan_import(
        &state.configs_snapshot(),
        &state.groups_snapshot(),
        backup,
        mode,
    );
    let (agents, agents_imported, agents_skipped) = plan_agent_import(
        &state.agents_snapshot(),
        incoming_agents,
        &forwards,
        &groups,
        &forward_id_map,
        mode,
    );
    result.agents_imported = agents_imported;
    result.agents_skipped = agents_skipped;

    if result.replaced {
        // Live tunnels belong to the old config; stop them before swapping it.
        crate::ops::forwards::run_stop_all(state).await?;
    }

    // Variables first, so no forward/agent ever references one that is not there.
    state.replace_variables(variables);
    state.replace_configs(forwards);
    state.replace_groups(groups);
    state.replace_agents(agents);
    state.persist_variables().await?;
    state.persist_forwards().await?;
    state.persist_groups().await?;
    state.persist_agents().await?;
    state.emit_variables_changed();
    state.emit_forwards_changed();
    state.emit_groups_changed();
    state.emit_agents_changed();
    // Secrets of variables the import dropped (best-effort: the config no
    // longer references them either way).
    // Bindings the import left without a forward go (spec 03 §24).
    crate::ops::variables::prune_bindings_locked(state).await?;
    for name in orphaned_secrets {
        if let Err(e) = state.delete_password_checked(&secret_account(&name)).await {
            tracing::warn!(variable = %name, error = %e, "could not delete a dropped variable's secret");
        }
    }

    tracing::info!(
        imported = result.imported,
        skipped = result.skipped,
        agents_imported = result.agents_imported,
        agents_skipped = result.agents_skipped,
        replaced = result.replaced,
        "imported backup"
    );
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::models::AgentKind;

    fn fwd(id: &str, local_port: u16, bind: &str, group: Option<&str>) -> ForwardConfig {
        ForwardConfig {
            id: id.into(),
            name: format!("fwd-{id}"),
            ssh_host: "h".into(),
            ssh_port: 22,
            ssh_username: "u".into(),
            identity_file_path: None,
            has_stored_password: false,
            local_bind_address: bind.into(),
            local_port,
            remote_host: "r".into(),
            remote_port: 5432,
            keep_alive_interval_sec: 30,
            keep_alive_max_count: 5,
            group_id: group.map(str::to_string),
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
            name: format!("group-{id}"),
            color: None,
            order: 0,
            collapsed: false,
        }
    }

    fn by_name<'a>(agents: &'a [AgentConfig], name: &str) -> &'a AgentConfig {
        agents.iter().find(|a| a.name == name).expect(name)
    }

    fn agent(id: &str, name: &str, url: &str) -> AgentConfig {
        AgentConfig {
            id: id.into(),
            name: name.into(),
            kind: AgentKind::Web,
            group_id: None,
            forward_id: None,
            url: url.into(),
            health_path: "/".into(),
        }
    }

    const ID1: &str = "11111111-1111-4111-8111-111111111111";
    const ID2: &str = "22222222-2222-4222-8222-222222222222";
    const ID3: &str = "33333333-3333-4333-8333-333333333333";
    const ID4: &str = "44444444-4444-4444-8444-444444444444";
    const FWD1: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const FWD2: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

    #[test]
    fn replace_sanitizes_agents_and_resolves_references() {
        let current = vec![agent(ID4, "Current", "http://127.0.0.1:9999/")];
        let mut alpha = agent(ID1, " Alpha ", "http://localhost:43080/");
        alpha.health_path = " /health ".into();
        alpha.group_id = Some(" g1 ".into());
        alpha.forward_id = Some(FWD1.into());

        let mut duplicate_id = agent(ID1, "Beta", "http://127.0.0.1:43081/");
        duplicate_id.kind = AgentKind::Dsh;

        let mut bad_health = agent(ID3, "BadHealth", "http://127.0.0.1:43083/");
        bad_health.health_path = "health".into();

        let incoming = vec![
            alpha,
            duplicate_id,
            agent(ID2, "alpha", "http://127.0.0.1:43082/"), // dup name (case-insensitive)
            agent(ID3, "BadQuery", "http://127.0.0.1:43083/?token=secret"),
            bad_health,
            agent(ID3, "", "http://127.0.0.1:43083/"),
            agent("legacy-id", "Gamma", "https://agent.example/"),
        ];

        let final_forwards = vec![fwd(FWD1, 43080, "127.0.0.1", Some("fg"))];
        let final_groups = vec![grp("g1")];
        let forward_id_map = HashMap::from([(FWD1.to_string(), FWD1.to_string())]);

        let (agents, imported, skipped) = plan_agent_import(
            &current,
            Some(incoming),
            &final_forwards,
            &final_groups,
            &forward_id_map,
            ImportMode::Replace,
        );

        assert_eq!(imported, 3, "Alpha, Beta and Gamma survive");
        assert_eq!(skipped, 0);
        let names: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "Beta", "Gamma"]);

        let alpha = &agents[0];
        assert_eq!(alpha.id, ID1);
        assert_eq!(alpha.url, "http://127.0.0.1:43080/");
        assert_eq!(alpha.health_path, "/health");
        assert_eq!(alpha.group_id.as_deref(), Some("g1"));
        assert_eq!(alpha.forward_id.as_deref(), Some(FWD1));

        // A duplicate valid id is replaced by a fresh unique uuid.
        let beta = &agents[1];
        assert_ne!(beta.id, ID1);
        assert!(uuid::Uuid::parse_str(&beta.id).is_ok());
        assert_eq!(beta.kind, AgentKind::Dsh);

        // A non-uuid legacy id is replaced too; the direct URL is preserved.
        let gamma = &agents[2];
        assert_ne!(gamma.id, "legacy-id");
        assert!(uuid::Uuid::parse_str(&gamma.id).is_ok());
        assert_eq!(gamma.url, "https://agent.example/");
    }

    #[test]
    fn forward_references_are_remapped_and_listener_checked() {
        let f_ok = fwd(FWD1, 43080, "0.0.0.0", Some("fg"));
        let mut f_bad_bind = fwd(FWD2, 43081, "10.0.0.5", None);
        f_bad_bind.id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc".into();
        let mut f_bad_port = fwd(FWD2, 43082, "127.0.0.1", None);
        f_bad_port.id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd".into();
        let final_forwards = vec![f_ok, f_bad_bind, f_bad_port];
        let final_groups = vec![grp("g1")];
        let forward_id_map = HashMap::from([
            ("old-ok".to_string(), FWD1.to_string()),
            (
                "old-bind".to_string(),
                "cccccccc-cccc-4ccc-8ccc-cccccccccccc".to_string(),
            ),
            (
                "old-port".to_string(),
                "dddddddd-dddd-4ddd-8ddd-dddddddddddd".to_string(),
            ),
            ("old-missing".to_string(), "gone".to_string()),
        ]);

        let mk = |id: &str, name: &str, url: &str, forward: &str, group: Option<&str>| {
            let mut a = agent(id, name, url);
            a.forward_id = Some(forward.into());
            a.group_id = group.map(str::to_string);
            a
        };
        let incoming = vec![
            // Compatible listener; unknown group is dropped, and the forward's
            // own group "fg" is NOT inherited.
            mk(
                ID1,
                "Ok",
                "http://127.0.0.1:43080/",
                "old-ok",
                Some("missing"),
            ),
            // Bind address not reachable at 127.0.0.1 -> direct URL.
            mk(ID2, "BadBind", "http://127.0.0.1:43081/", "old-bind", None),
            // URL port does not match the forward's local port -> direct URL.
            mk(ID3, "BadPort", "http://127.0.0.1:43080/", "old-port", None),
            // Non-loopback URL cannot be forward-backed -> direct URL.
            mk(ID4, "NonLoopback", "https://agent.example/", "old-ok", None),
            // Old id not in the map -> direct URL.
            mk(
                "55555555-5555-4555-8555-555555555555",
                "Unmapped",
                "http://127.0.0.1:43080/",
                "unknown-id",
                None,
            ),
            // Mapped id missing from the final forwards -> direct URL.
            mk(
                "66666666-6666-4666-8666-666666666666",
                "MappedMissing",
                "http://127.0.0.1:43080/",
                "old-missing",
                None,
            ),
            // Compatible and explicit known group survives; duplicate id is
            // re-minted because "Ok" already kept ID1.
            mk(
                ID1,
                "DuplicateName",
                "http://127.0.0.1:43080/",
                "old-ok",
                Some("g1"),
            ),
        ];

        let (agents, imported, _) = plan_agent_import(
            &[],
            Some(incoming),
            &final_forwards,
            &final_groups,
            &forward_id_map,
            ImportMode::Replace,
        );
        assert_eq!(imported, 6);

        let ok = by_name(&agents, "Ok");
        assert_eq!(ok.forward_id.as_deref(), Some(FWD1));
        assert_eq!(ok.group_id, None, "a forward's group is never inherited");

        assert_eq!(by_name(&agents, "BadBind").forward_id, None);
        assert_eq!(by_name(&agents, "BadBind").url, "http://127.0.0.1:43081/");
        assert_eq!(by_name(&agents, "BadPort").forward_id, None);
        assert_eq!(by_name(&agents, "BadPort").url, "http://127.0.0.1:43080/");
        assert_eq!(by_name(&agents, "NonLoopback").forward_id, None);
        assert_eq!(
            by_name(&agents, "NonLoopback").url,
            "https://agent.example/"
        );
        assert_eq!(by_name(&agents, "Unmapped").forward_id, None);
        assert_eq!(by_name(&agents, "MappedMissing").forward_id, None);

        let explicit = by_name(&agents, "DuplicateName");
        assert_ne!(explicit.id, ID1, "a duplicate id is re-minted");
        assert!(uuid::Uuid::parse_str(&explicit.id).is_ok());
        assert_eq!(explicit.forward_id.as_deref(), Some(FWD1));
        assert_eq!(explicit.group_id.as_deref(), Some("g1"));
    }

    #[test]
    fn merge_appends_new_agents_and_skips_id_or_name_duplicates() {
        let current = vec![
            agent(ID1, "Alpha", "http://127.0.0.1:43080/"),
            agent(ID2, "Beta", "http://127.0.0.1:43081/"),
        ];
        let incoming = vec![
            agent(ID1, "Gamma", "http://127.0.0.1:43082/"), // id dup
            agent(ID3, "alpha", "http://127.0.0.1:43082/"), // name dup (case-insensitive)
            agent(ID4, "Delta", "http://127.0.0.1:43083/"), // new
            agent(ID4, "delta", "http://127.0.0.1:43084/"), // dup name within backup -> dropped
        ];
        let (agents, imported, skipped) = plan_agent_import(
            &current,
            Some(incoming),
            &[],
            &[],
            &HashMap::new(),
            ImportMode::Merge,
        );
        assert_eq!(agents.len(), 3);
        assert_eq!(imported, 1);
        assert_eq!(skipped, 2);
        assert_eq!(
            agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            vec!["Alpha", "Beta", "Delta"]
        );
        assert_eq!(agents[2].id, ID4);
    }

    #[test]
    fn merge_remaps_a_natural_key_duplicate_forward_reference() {
        let existing_forward = fwd(FWD1, 43080, "127.0.0.1", None);
        let backup_forward_id = FWD2;
        let forward_id_map = HashMap::from([(backup_forward_id.to_string(), FWD1.to_string())]);
        let mut incoming_agent = agent(ID1, "Agent", "http://127.0.0.1:43080/");
        incoming_agent.forward_id = Some(backup_forward_id.into());

        let (agents, imported, skipped) = plan_agent_import(
            &[],
            Some(vec![incoming_agent]),
            std::slice::from_ref(&existing_forward),
            &[],
            &forward_id_map,
            ImportMode::Merge,
        );
        assert_eq!(imported, 1);
        assert_eq!(skipped, 0);
        assert_eq!(agents[0].forward_id.as_deref(), Some(FWD1));
    }

    #[test]
    fn agents_without_a_matching_forward_stay_direct_url() {
        let mut incoming_agent = agent(ID1, "Agent", "http://127.0.0.1:43080/");
        incoming_agent.forward_id = Some(FWD1.into());
        let (agents, imported, _) = plan_agent_import(
            &[],
            Some(vec![incoming_agent]),
            &[],
            &[],
            &HashMap::new(),
            ImportMode::Replace,
        );
        assert_eq!(imported, 1);
        assert_eq!(agents[0].forward_id, None);
        assert_eq!(agents[0].url, "http://127.0.0.1:43080/");
    }

    #[test]
    fn legacy_backup_without_agents_keeps_current_agents_in_both_modes() {
        let current = vec![
            agent(ID1, "Alpha", "http://127.0.0.1:43080/"),
            agent(ID2, "Beta", "http://127.0.0.1:43081/"),
        ];
        for mode in [ImportMode::Replace, ImportMode::Merge] {
            let (agents, imported, skipped) =
                plan_agent_import(&current, None, &[], &[], &HashMap::new(), mode);
            assert_eq!(
                agents, current,
                "a pre-agents backup must not wipe agents ({mode:?})"
            );
            assert_eq!((imported, skipped), (0, 0));
        }
    }

    #[test]
    fn legacy_replace_clears_dangling_references_but_keeps_matching_ids() {
        // Current agent points at the current forward FWD1; the legacy backup
        // (no agents) brings a forward with the same id FWD1, so the link is
        // still valid after Replace.
        let mut current_agent = agent(ID1, "Alpha", "http://127.0.0.1:43080/");
        current_agent.forward_id = Some(FWD1.into());
        current_agent.group_id = Some("g1".into());

        let final_forwards = vec![fwd(FWD1, 43080, "127.0.0.1", None)];
        let final_groups = vec![grp("g1")];
        let forward_id_map = HashMap::from([(FWD1.to_string(), FWD1.to_string())]);
        let (agents, _, _) = plan_agent_import(
            &[current_agent.clone()],
            None,
            &final_forwards,
            &final_groups,
            &forward_id_map,
            ImportMode::Replace,
        );
        assert_eq!(agents, vec![current_agent.clone()]);

        // Backup's forward has a different id: the old forward link is dropped.
        let other_id = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
        let other_forwards = vec![fwd(other_id, 43080, "127.0.0.1", None)];
        let other_map = HashMap::from([(other_id.to_string(), other_id.to_string())]);
        let (agents, _, _) = plan_agent_import(
            &[current_agent],
            None,
            &other_forwards,
            &[],
            &other_map,
            ImportMode::Replace,
        );
        assert_eq!(agents[0].forward_id, None);
        assert_eq!(agents[0].group_id, None);
    }

    #[test]
    fn explicit_empty_agents_section_clears_agents_on_replace() {
        let current = vec![agent(ID1, "Alpha", "http://127.0.0.1:43080/")];
        let (agents, imported, skipped) = plan_agent_import(
            &current,
            Some(vec![]),
            &[],
            &[],
            &HashMap::new(),
            ImportMode::Replace,
        );
        assert!(agents.is_empty(), "an explicit empty agents list replaces");
        assert_eq!((imported, skipped), (0, 0));
    }
}
