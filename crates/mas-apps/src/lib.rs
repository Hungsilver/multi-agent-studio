//! Apps Studio module.

pub mod catalog;
pub mod iis;
pub mod manager;
pub mod procs;
pub mod scanner;

use std::sync::Arc;

use mas_core::contracts::Dialogs;
use mas_core::{fail, route, Ctx, Migration, Module, Result, Router};
use serde_json::{json, Value};

use crate::catalog::{AppConfig, CatalogStore};
use crate::manager::Manager;

pub struct AppsModule {
    ctx: Arc<Ctx>,
    pub mgr: Arc<Manager>,
}

impl AppsModule {
    pub fn new(ctx: Arc<Ctx>) -> Arc<Self> {
        let mgr = Manager::new(CatalogStore::new(ctx.storage.clone()), ctx.paths.sub("app-logs"), ctx.events.clone());
        Arc::new(Self { ctx, mgr })
    }

    fn catalog(&self) -> &CatalogStore {
        &self.mgr.catalog
    }

    fn dialogs(&self) -> Option<Arc<dyn Dialogs>> {
        self.ctx.get::<dyn Dialogs>()
    }

    async fn remove(&self, ids: Vec<String>, stop: bool) -> Result<Value> {
        let cfg = self.catalog().read().await?;
        let ports: Vec<u16> = cfg.apps.iter().filter(|a| ids.contains(&a.id) && a.port > 0).map(|a| a.port).collect();
        if stop {
            let r = self.mgr.batch("stop", &ids).await?;
            if r["ok"] != true {
                let errs: Vec<String> = r["errors"].as_array().map(|a| a.iter().filter_map(|e| e.as_str().map(String::from)).collect()).unwrap_or_default();
                fail!("STOP_FAILED", "{}", errs.join("; "));
            }
        }
        for p in ports {
            self.mgr.stop_tunnel(p).await?;
        }
        let (removed, config) = self.catalog().remove(&ids, self.mgr.log_dir()).await?;
        let names: Vec<String> = removed.into_iter().map(|a: AppConfig| a.name).collect();
        Ok(json!({ "message": format!("Đã gỡ khỏi danh mục: {}", names.join(", ")), "config": config }))
    }

    async fn add_iis(&self, names: Vec<String>) -> Result<Value> {
        let sites = iis::sites();
        let ((added, updated), _) = self
            .catalog()
            .update(|c| {
                let (mut added, mut updated) = (0, 0);
                for n in &names {
                    let Some(s) = sites.iter().find(|s| &s.name == n) else { fail!("NOT_FOUND", "IIS không có site \"{n}\"") };
                    let mut slug = String::new();
                    for ch in s.name.to_lowercase().chars() {
                        if ch.is_ascii_alphanumeric() {
                            slug.push(ch);
                        } else if !slug.ends_with('-') {
                            slug.push('-');
                        }
                    }
                    let id = format!("iis-{}", slug.trim_matches('-'));
                    let entry = AppConfig {
                        id: id.clone(),
                        group: "IIS".into(),
                        name: s.name.clone(),
                        kind: "backend".into(),
                        port: s.port,
                        url: s.url.clone(),
                        dir: s.physical_path.clone(),
                        start: String::new(),
                        iis: Some(s.name.clone()),
                        ..Default::default()
                    };
                    match c.apps.iter().position(|a| a.id == id) {
                        Some(i) => {
                            c.apps[i] = entry;
                            updated += 1;
                        }
                        None => {
                            c.apps.push(entry);
                            added += 1;
                        }
                    }
                }
                let active: std::collections::HashSet<String> = c.apps.iter().map(|a| a.id.clone()).collect();
                c.removed.retain(|r| !active.contains(&r.id));
                Ok((added, updated))
            })
            .await?;
        Ok(json!({ "added": added, "updated": updated }))
    }
}

#[mas_core::async_trait]
impl Module for AppsModule {
    fn id(&self) -> &'static str {
        "apps"
    }
    fn migrations(&self) -> &'static [Migration] {
        catalog::MIGRATIONS
    }
    fn routes(self: Arc<Self>, r: &mut Router) {
        let s = self;
        route!(r, s, "getAppsConfig", |m, _a| m.catalog().read().await);
        route!(r, s, "updateAppsConfig", |m, a| m.catalog().update_config(a.get(0)?).await);
        route!(r, s, "scanAppsProjects", |m, a| {
            let roots: Option<Vec<String>> = a.opt(0)?;
            let ((scanned, total), cfg) = m
                .catalog()
                .update(|c| {
                    let targets = roots.clone().filter(|r| !r.is_empty()).unwrap_or_else(|| c.scan_roots.clone());
                    let n = scanner::rescan(c, &targets);
                    Ok((n, c.apps.len()))
                })
                .await?;
            Ok(json!({ "scannedCount": scanned, "totalCount": total, "config": cfg }))
        });
        route!(r, s, "listDevApps", |m, a| m.mgr.list(a.opt(0)?, false).await);
        route!(r, s, "addDevApp", |m, a| m.catalog().add_manual(a.get(0)?).await);
        route!(r, s, "updateDevApp", |m, a| m.catalog().update_app(&a.get::<String>(0)?, a.get(1)?).await);
        route!(r, s, "removeDevApps", |m, a| m.remove(a.get(0)?, a.or(1, false)?).await);
        route!(r, s, "restoreDevApps", |m, a| m.catalog().restore(&a.get::<Vec<String>>(0)?).await);
        route!(r, s, "setDevAppsAutoRestart", |m, a| m.catalog().set_auto_restart(&a.get::<Vec<String>>(0)?, a.get(1)?).await);
        route!(r, s, "runAppsBatch", |m, a| m.mgr.batch(&a.get::<String>(0)?, &a.get::<Vec<String>>(1)?).await);
        route!(r, s, "runAppMaintenance", |m, a| m.mgr.maintenance(&a.get::<String>(0)?, &a.get::<String>(1)?, a.or(2, false)?).await);
        route!(r, s, "getDevAppLog", |m, a| m.mgr.log(&a.get::<String>(0)?, a.opt(1)?).await);
        route!(r, s, "clearDevAppLog", |m, a| m.mgr.clear_log(&a.get::<String>(0)?));
        route!(r, s, "saveAppsProfile", |m, a| m.catalog().save_profile(&a.get::<String>(0)?, &a.get::<Vec<String>>(1)?).await);
        route!(r, s, "removeAppsProfile", |m, a| m.catalog().remove_profile(&a.get::<String>(0)?).await);
        route!(r, s, "stopPortOwner", |_m, a| procs::stop_port_owner(a.get(0)?).await);
        route!(r, s, "isIisInstalled", |_m, _a| Ok(iis::installed()));
        route!(r, s, "listIisSites", |_m, _a| Ok(tokio::task::spawn_blocking(iis::sites).await?));
        route!(r, s, "addIisApps", |m, a| m.add_iis(a.get(0)?).await);
        route!(r, s, "startAppTunnel", |m, a| m.mgr.start_tunnel(a.get(0)?, a.get(1)?).await);
        route!(r, s, "stopAppTunnel", |m, a| m.mgr.stop_tunnel(a.get(0)?).await);
        route!(r, s, "getAppShareInfo", |_m, a| {
            let url: Option<String> = a.opt(3)?;
            Ok(manager::share_info(&a.get::<String>(0)?, &a.or::<String>(1, String::new())?, a.or(2, 0u16)?, url.as_deref()))
        });
        route!(r, s, "exportAppsCatalogDialog", |m, _a| {
            let Some(d) = m.dialogs() else { return Ok(None) };
            match d.save_file("Xuất danh mục Ứng dụng (JSON)", "multi-agent-studio-apps.json", "json").await {
                Some(p) => m.catalog().export_to(&p).await.map(Some),
                None => Ok(None),
            }
        });
        route!(r, s, "importAppsCatalogDialog", |m, _a| {
            let Some(d) = m.dialogs() else { return Ok(None) };
            match d.open_file("Nhập danh mục Ứng dụng (JSON)", "json").await {
                Some(p) => m.catalog().import_from(&p).await.map(Some),
                None => Ok(None),
            }
        });
    }

    async fn shutdown(&self) {
        // Dev apps keep running after the studio closes (as in v1); tunnels do not.
        self.mgr.stop_all_tunnels().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_new_tunnel_once_exit_cleanup_started() {
        let m = AppsModule::new(Ctx::for_tests());
        m.mgr.stop_all_tunnels().await;
        assert_eq!(m.mgr.start_tunnel(5173, "web".into()).await.unwrap_err().code, "CLOSING");
    }
}
