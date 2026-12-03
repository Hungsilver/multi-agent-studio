//! Module system: every tool (git, ai, apps, ...) is a `Module` that owns its
//! migrations and RPC routes. Modules talk to each other only through service
//! traits registered in [`Ctx`], never by importing each other's crates.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::RwLock;

use crate::error::Result;
use crate::events::Events;
use crate::paths::Paths;
use crate::router::Router;
use crate::secrets::Secrets;
use crate::storage::{Migration, Storage};

/// Shared infrastructure handed to every module.
pub struct Ctx {
    pub storage: Storage,
    pub events: Events,
    pub secrets: Secrets,
    pub paths: Paths,
    services: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl Ctx {
    pub fn new(storage: Storage, events: Events, secrets: Secrets, paths: Paths) -> Arc<Self> {
        Arc::new(Self { storage, events, secrets, paths, services: RwLock::default() })
    }

    /// In-memory context for tests.
    pub fn for_tests() -> Arc<Self> {
        let dir = std::env::temp_dir().join(format!("mas-test-{}", uuid::Uuid::new_v4()));
        Self::new(Storage::in_memory().expect("sqlite"), Events::new(), Secrets::in_memory(), Paths::at(dir))
    }

    /// Publish a service, usually `Arc<dyn SomeTrait>`. Later calls replace earlier ones.
    pub fn provide<T: ?Sized + Send + Sync + 'static>(&self, svc: Arc<T>) {
        self.services.write().insert(TypeId::of::<Arc<T>>(), Arc::new(svc));
    }

    pub fn get<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.services
            .read()
            .get(&TypeId::of::<Arc<T>>())
            .and_then(|b| b.downcast_ref::<Arc<T>>())
            .cloned()
    }
}

#[async_trait]
pub trait Module: Send + Sync + 'static {
    fn id(&self) -> &'static str;
    fn migrations(&self) -> &'static [Migration] {
        &[]
    }
    /// Register RPC methods.
    fn routes(self: Arc<Self>, router: &mut Router);
    /// Called after every module's migrations ran and routes were registered.
    async fn start(&self) -> Result<()> {
        Ok(())
    }
    /// Called in reverse registration order on quit.
    async fn shutdown(&self) {}
}

/// Owns the modules and the merged router.
pub struct Studio {
    pub ctx: Arc<Ctx>,
    pub router: Arc<Router>,
    modules: Vec<Arc<dyn Module>>,
}

pub struct StudioBuilder {
    ctx: Arc<Ctx>,
    router: Router,
    modules: Vec<Arc<dyn Module>>,
}

impl Studio {
    pub fn builder(ctx: Arc<Ctx>) -> StudioBuilder {
        StudioBuilder { ctx, router: Router::new(), modules: Vec::new() }
    }

    pub fn modules(&self) -> impl Iterator<Item = &Arc<dyn Module>> {
        self.modules.iter()
    }

    /// Shut modules down in reverse order, each bounded by `per_module`.
    pub async fn shutdown(&self, per_module: Duration) {
        for m in self.modules.iter().rev() {
            if tokio::time::timeout(per_module, m.shutdown()).await.is_err() {
                tracing::warn!(module = m.id(), "shutdown timed out");
            }
        }
    }
}

impl StudioBuilder {
    pub fn ctx(&self) -> &Arc<Ctx> {
        &self.ctx
    }

    pub fn module<M: Module>(mut self, m: Arc<M>) -> Result<Self> {
        self.ctx.storage.migrate(m.migrations())?;
        m.clone().routes(&mut self.router);
        self.modules.push(m);
        Ok(self)
    }

    /// Extra routes owned by the shell (window controls and such).
    pub fn routes(mut self, f: impl FnOnce(&mut Router)) -> Self {
        f(&mut self.router);
        self
    }

    pub async fn start(self) -> Result<Studio> {
        for m in &self.modules {
            m.start().await?;
            tracing::info!(module = m.id(), "started");
        }
        Ok(Studio { ctx: self.ctx, router: Arc::new(self.router), modules: self.modules })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    trait Greeter: Send + Sync {
        fn hi(&self) -> String;
    }
    struct En;
    impl Greeter for En {
        fn hi(&self) -> String {
            "hi".into()
        }
    }

    #[tokio::test]
    async fn services_resolve_by_trait() {
        let ctx = Ctx::for_tests();
        ctx.provide::<dyn Greeter>(Arc::new(En));
        assert_eq!(ctx.get::<dyn Greeter>().unwrap().hi(), "hi");
        assert!(ctx.get::<String>().is_none());
    }
}
