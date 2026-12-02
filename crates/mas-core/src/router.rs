//! Transport-agnostic RPC router. Every module registers named methods here;
//! the Tauri shell and the dev bridge both dispatch into the same router, and a
//! future native shell can call it in-process.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AppError, Result};

/// Positional arguments, mirroring the TypeScript `WorkspaceApi` signatures.
#[derive(Debug, Default, Clone)]
pub struct Args(pub Vec<Value>);

impl Args {
    /// Required argument. `null`/missing is rejected unless `T` accepts it.
    pub fn get<T: DeserializeOwned>(&self, i: usize) -> Result<T> {
        let v = self.0.get(i).cloned().unwrap_or(Value::Null);
        serde_json::from_value(v)
            .map_err(|e| AppError::invalid(format!("Tham số #{} không hợp lệ: {e}", i + 1)))
    }
    /// Optional argument: missing or `null` yields `None`.
    pub fn opt<T: DeserializeOwned>(&self, i: usize) -> Result<Option<T>> {
        match self.0.get(i) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => serde_json::from_value(v.clone())
                .map(Some)
                .map_err(|e| AppError::invalid(format!("Tham số #{} không hợp lệ: {e}", i + 1))),
        }
    }
    /// Optional argument with a default.
    pub fn or<T: DeserializeOwned>(&self, i: usize, default: T) -> Result<T> {
        Ok(self.opt(i)?.unwrap_or(default))
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

type Handler = Arc<dyn Fn(Args) -> BoxFuture<'static, Result<Value>> + Send + Sync>;

#[derive(Default, Clone)]
pub struct Router {
    routes: HashMap<&'static str, Handler>,
}

impl Router {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an async method. Panics on duplicate names: that is a wiring bug.
    pub fn add<F, Fut, R>(&mut self, name: &'static str, f: F) -> &mut Self
    where
        F: Fn(Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R>> + Send + 'static,
        R: Serialize + 'static,
    {
        let f = Arc::new(f);
        let handler: Handler = Arc::new(move |args| {
            let f = f.clone();
            Box::pin(async move {
                let out = f(args).await?;
                serde_json::to_value(out).map_err(|e| AppError::internal(e.to_string()))
            })
        });
        assert!(self.routes.insert(name, handler).is_none(), "duplicate route {name}");
        self
    }

    pub fn merge(&mut self, other: Router) {
        for (k, v) in other.routes {
            assert!(self.routes.insert(k, v).is_none(), "duplicate route {k}");
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.routes.contains_key(name)
    }

    pub fn methods(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.routes.keys().copied().collect();
        v.sort_unstable();
        v
    }

    pub async fn call(&self, method: &str, args: Vec<Value>) -> Result<Value> {
        let Some(h) = self.routes.get(method) else {
            return Err(AppError::new("UNKNOWN_METHOD", format!("Không có phương thức '{method}'")));
        };
        let h = h.clone();
        // Own task: a panicking handler becomes an error instead of killing the transport.
        match tokio::spawn(h(Args(args))).await {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(method, "handler panicked: {e}");
                Err(AppError::internal(format!("Lỗi nội bộ khi xử lý '{method}'")))
            }
        }
    }
}

/// Register a method that calls into a shared service:
/// `route!(router, svc, "getRepoSummary", |s, a| s.summary(a.get(0)?).await);`
#[macro_export]
macro_rules! route {
    ($router:expr, $svc:expr, $name:literal, |$s:ident, $a:ident| $body:expr) => {{
        let svc = $svc.clone();
        $router.add($name, move |$a: $crate::Args| {
            let $s = svc.clone();
            async move { $body }
        });
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dispatches_and_validates_args() {
        let mut r = Router::new();
        r.add("sum", |a: Args| async move {
            let x: i64 = a.get(0)?;
            let y: Option<i64> = a.opt(1)?;
            Ok(x + y.unwrap_or(0))
        });
        assert_eq!(r.call("sum", vec![2.into(), 3.into()]).await.unwrap(), Value::from(5));
        assert_eq!(r.call("sum", vec![2.into()]).await.unwrap(), Value::from(2));
        let err = r.call("sum", vec!["x".into()]).await.unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");
        assert_eq!(r.call("nope", vec![]).await.unwrap_err().code, "UNKNOWN_METHOD");
    }

    #[tokio::test]
    async fn panicking_handler_becomes_error() {
        let mut r = Router::new();
        r.add("boom", |a: Args| async move {
            if a.is_empty() {
                panic!("boom");
            }
            Ok(())
        });
        assert_eq!(r.call("boom", vec![]).await.unwrap_err().code, "INTERNAL");
    }
}
