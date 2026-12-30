//! Group & tag service fns (spec 02 §6.2), Tauri-free so the webview, the tray,
//! the CLI socket and the web transport share one implementation. Per-group bulk is
//! distinct from global `start_all`/`stop_all` (AGENTS.md §1).

use std::sync::Arc;

use uuid::Uuid;

use crate::error::AppError;
use crate::ssh::engine;
use crate::state::models::{ForwardStatus, GroupInput, TunnelGroup};
use crate::state::AppState;

/// `list_groups` — all groups (boot / rehydrate).
pub fn list_groups(state: &Arc<AppState>) -> Vec<TunnelGroup> {
    state.groups_snapshot()
}

/// `create_group` — append a new group with a fresh uuid; `order` is the next
/// index after the current highest so new folders sort last.
pub async fn create_group(
    state: &Arc<AppState>,
    input: GroupInput,
) -> Result<TunnelGroup, AppError> {
    let next_order = state
        .groups_snapshot()
        .iter()
        .map(|g| g.order)
        .max()
        .map(|m| m + 1)
        .unwrap_or(0);
    let group = TunnelGroup {
        id: Uuid::new_v4().to_string(),
        name: input.name,
        color: input.color,
        order: next_order,
        collapsed: input.collapsed,
    };
    state.upsert_group(group.clone());
    state.persist_groups().await?;
    state.emit_groups_changed();
    Ok(group)
}

/// `update_group` — rename/recolor and persist the `collapsed` flag (toggling a
/// folder open/closed survives restarts — spec 04 §2). `order` is preserved.
pub async fn update_group(
    state: &Arc<AppState>,
    id: String,
    input: GroupInput,
) -> Result<TunnelGroup, AppError> {
    let existing = state
        .groups_snapshot()
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| AppError::NotFound(format!("group {id}")))?;

    let group = TunnelGroup {
        id,
        name: input.name,
        color: input.color,
        order: existing.order,
        collapsed: input.collapsed,
    };
    state.upsert_group(group.clone());
    state.persist_groups().await?;
    state.emit_groups_changed();
    Ok(group)
}

/// `delete_group` — remove the shared group; every forward and agent assigned
/// to it has its `group_id` cleared so nothing is orphaned (spec 02 §6.2).
pub async fn delete_group(state: &Arc<AppState>, id: String) -> Result<(), AppError> {
    if !state.remove_group(&id) {
        return Err(AppError::NotFound(format!("group {id}")));
    }

    // Detach forwards from the deleted folder.
    let mut forwards_changed = false;
    for mut cfg in state.configs_snapshot() {
        if cfg.group_id.as_deref() == Some(id.as_str()) {
            cfg.group_id = None;
            state.upsert_config(cfg);
            forwards_changed = true;
        }
    }

    // Groups are shared with agents: detach them from the deleted folder too.
    let mut agents_changed = false;
    for mut agent in state.agents_snapshot() {
        if agent.group_id.as_deref() == Some(id.as_str()) {
            agent.group_id = None;
            state.upsert_agent(agent);
            agents_changed = true;
        }
    }

    state.persist_groups().await?;
    state.emit_groups_changed();
    if forwards_changed {
        state.persist_forwards().await?;
        state.emit_forwards_changed();
    }
    if agents_changed {
        state.persist_agents().await?;
        state.emit_agents_changed();
    }
    Ok(())
}

/// `reorder_groups` — set the folder display order to `ordered_ids`. Known
/// groups come first in the requested order, any omitted group is appended in
/// its existing relative order (never drop a folder), and unknown ids are
/// ignored. The persisted `order` field is then renumbered 0..n so the list
/// order and the sort key stay in lockstep.
pub async fn reorder(state: &Arc<AppState>, ordered_ids: &[String]) -> Result<(), AppError> {
    let reordered = reorder_groups(state.groups_snapshot(), ordered_ids);
    state.replace_groups(reordered);
    state.persist_groups().await?;
    state.emit_groups_changed();
    Ok(())
}

/// Reorder `current` to match `ordered_ids` (same contract as
/// `ops::forwards::reorder_configs`) and assign sequential `order` values
/// 0..n. Pure — unit-testable.
fn reorder_groups(current: Vec<TunnelGroup>, ordered_ids: &[String]) -> Vec<TunnelGroup> {
    let mut reordered: Vec<TunnelGroup> = Vec::with_capacity(current.len());
    for id in ordered_ids {
        if let Some(group) = current.iter().find(|g| &g.id == id) {
            reordered.push(group.clone());
        }
    }
    for group in &current {
        if !ordered_ids.contains(&group.id) {
            reordered.push(group.clone());
        }
    }
    for (index, group) in reordered.iter_mut().enumerate() {
        group.order = index as u32;
    }
    reordered
}

/// `assign_forward_group` — move a forward into a folder (or `None` = ungrouped).
pub async fn assign_forward_group(
    state: &Arc<AppState>,
    forward_id: String,
    group_id: Option<String>,
) -> Result<(), AppError> {
    let mut cfg = state
        .get_config(&forward_id)
        .ok_or_else(|| AppError::NotFound(format!("forward {forward_id}")))?;

    // Reject an unknown target group so a forward never points at a dead folder.
    if let Some(gid) = &group_id {
        if !state.groups_snapshot().iter().any(|g| &g.id == gid) {
            return Err(AppError::NotFound(format!("group {gid}")));
        }
    }

    cfg.group_id = group_id;
    state.upsert_config(cfg);
    state.persist_forwards().await?;
    state.emit_forwards_changed();
    Ok(())
}

/// `start_group` — connect every forward in the folder (per-group bulk). Reuses
/// the same start policy as the global sweep but scoped to one folder.
pub async fn start_group(state: &Arc<AppState>, group_id: String) -> Result<(), AppError> {
    start_group_where(state, group_id, |_| true).await
}

/// [`start_group`] over the forwards `include` accepts (see
/// `ops::forwards::run_start_all_where`).
pub async fn start_group_where(
    state: &Arc<AppState>,
    group_id: String,
    include: impl Fn(&crate::state::models::ForwardConfig) -> bool,
) -> Result<(), AppError> {
    for cfg in state.configs_snapshot() {
        if cfg.group_id.as_deref() != Some(group_id.as_str()) || !include(&cfg) {
            continue;
        }
        match state.registry.current_status(&cfg.id) {
            Some(ForwardStatus::Connected)
            | Some(ForwardStatus::Connecting)
            | Some(ForwardStatus::Disconnecting) => {}
            Some(ForwardStatus::Error) => {
                if let Err(e) = engine::retry_forward(state, &cfg.id).await {
                    tracing::error!(tunnel = %cfg.id, error = %e, "start_group: retry failed");
                }
            }
            Some(ForwardStatus::Disconnected) | None => {
                if let Err(e) = engine::connect_forward(state, &cfg.id).await {
                    tracing::error!(tunnel = %cfg.id, error = %e, "start_group: connect failed");
                }
            }
        }
    }
    Ok(())
}

/// `stop_group` — disconnect every live forward in the folder (per-group bulk).
pub async fn stop_group(state: &Arc<AppState>, group_id: String) -> Result<(), AppError> {
    // Snapshot ids first (the live set is scoped to this folder's forwards).
    let ids: Vec<String> = state
        .configs_snapshot()
        .into_iter()
        .filter(|c| c.group_id.as_deref() == Some(group_id.as_str()))
        .map(|c| c.id)
        .collect();
    for id in ids {
        if state.registry.contains(&id) {
            if let Err(e) = engine::disconnect_forward(state, &id, true).await {
                tracing::error!(tunnel = %id, error = %e, "stop_group: disconnect failed");
            }
        }
    }
    Ok(())
}

/// `list_tags` — the derived union of every forward's tags, sorted + de-duped
/// (spec 04 §2 — tags are free-form strings on the forwards).
pub fn list_tags(state: &Arc<AppState>) -> Vec<String> {
    let mut tags: Vec<String> = state
        .configs_snapshot()
        .into_iter()
        .flat_map(|c| c.tags)
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, order: u32) -> TunnelGroup {
        TunnelGroup {
            id: id.into(),
            name: id.into(),
            color: None,
            order,
            collapsed: false,
        }
    }

    #[test]
    fn reorder_moves_known_ids_preserves_omitted_and_renumbers() {
        let current = vec![group("a", 0), group("b", 1), group("c", 2)];
        // Request reverses b,c and omits a + names an unknown id.
        let ordered = vec!["c".to_string(), "b".to_string(), "zzz".to_string()];
        let out = reorder_groups(current, &ordered);
        // Requested known ids first (c, b), then the omitted one (a); unknown dropped.
        assert_eq!(
            out.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
            ["c", "b", "a"]
        );
        // `order` is renumbered sequentially to match the new list order.
        assert_eq!(out.iter().map(|g| g.order).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn reorder_accepts_a_complete_permutation() {
        let current = vec![group("a", 0), group("b", 1), group("c", 2)];
        let ordered = vec!["b".to_string(), "c".to_string(), "a".to_string()];
        let out = reorder_groups(current, &ordered);
        assert_eq!(
            out.iter().map(|g| g.id.clone()).collect::<Vec<_>>(),
            ["b", "c", "a"]
        );
        assert_eq!(out.iter().map(|g| g.order).collect::<Vec<_>>(), [0, 1, 2]);
    }
}
