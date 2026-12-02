//! Every method of the UI's `WorkspaceApi` must be served by the core router
//! (or by the Tauri shell for window-scoped ones), so no v1 feature is lost.

use std::collections::BTreeSet;

/// Handled directly by the shell (they depend on the calling window) or are push listeners.
const SHELL_ONLY: &[&str] = &["windowMinimize", "windowMaximize", "windowClose", "desktopNote"];

fn ui_methods() -> BTreeSet<String> {
    let src = include_str!("../../../ui/src/shared/types/ipc.ts");
    let body = &src[src.find("export interface WorkspaceApi").expect("WorkspaceApi")..];
    let body = &body[..body.find("\n}").unwrap()];
    body.lines()
        .filter_map(|l| {
            // Top-level members only (two-space indent), not fields of nested object types.
            let t = l.strip_prefix("  ").filter(|t| !t.starts_with(' '))?;
            let name: String = t.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            (!name.is_empty() && t[name.len()..].trim_start().starts_with(':')).then_some(name)
        })
        .filter(|n| !(n.starts_with("on") && n.chars().nth(2).map(|c| c.is_ascii_uppercase()).unwrap_or(false)))
        .filter(|n| !SHELL_ONLY.contains(&n.as_str()))
        .collect()
}

#[tokio::test]
async fn router_covers_workspace_api() {
    let dir = tempfile::tempdir().unwrap();
    let opts = mas_app::Options { paths: mas_core::Paths::at(dir.path()), secrets: mas_core::Secrets::in_memory() };
    // Same shell routes the dev server registers.
    let studio = mas_app::build_studio(opts, mas_app::devserver_shell_routes).await.unwrap();
    let missing: Vec<String> = ui_methods().into_iter().filter(|m| !studio.router.has(m)).collect();
    assert!(missing.is_empty(), "UI methods without a handler: {missing:?}");
    assert!(ui_methods().len() > 150, "parser found too few methods");
}
