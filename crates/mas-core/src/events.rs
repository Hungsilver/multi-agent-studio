//! Push events from the core to whatever UI is attached.
//!
//! Producers call [`Events::emit`]; a background task coalesces everything that
//! arrives within one frame (16 ms) into a single batch per channel, so a burst
//! of AI tokens or terminal output costs one UI message instead of hundreds.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;

/// Receives batched events. Implemented by the Tauri shell and the dev bridge.
pub trait PushSink: Send + Sync + 'static {
    fn push(&self, channel: &str, items: &[Value]);
}

#[derive(Clone)]
pub struct Events {
    tx: mpsc::UnboundedSender<(&'static str, Value)>,
    sinks: Arc<RwLock<Vec<Arc<dyn PushSink>>>>,
}

pub const FLUSH_INTERVAL: Duration = Duration::from_millis(16);

impl Events {
    /// Must be called inside a Tokio runtime (so no `Default`: it would hide that).
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let sinks: Arc<RwLock<Vec<Arc<dyn PushSink>>>> = Arc::default();
        tokio::spawn(run_batcher(rx, sinks.clone()));
        Self { tx, sinks }
    }

    pub fn add_sink(&self, sink: Arc<dyn PushSink>) {
        self.sinks.write().push(sink);
    }

    pub fn remove_sink(&self, sink: &Arc<dyn PushSink>) {
        self.sinks.write().retain(|s| !Arc::ptr_eq(s, sink));
    }

    pub fn emit<T: Serialize>(&self, channel: &'static str, payload: T) {
        match serde_json::to_value(payload) {
            Ok(v) => {
                let _ = self.tx.send((channel, v));
            }
            Err(e) => tracing::warn!(channel, "event not serializable: {e}"),
        }
    }
}

async fn run_batcher(
    mut rx: mpsc::UnboundedReceiver<(&'static str, Value)>,
    sinks: Arc<RwLock<Vec<Arc<dyn PushSink>>>>,
) {
    // Keeps channel order stable inside a batch.
    let mut order: Vec<&'static str> = Vec::new();
    let mut pending: HashMap<&'static str, Vec<Value>> = HashMap::new();
    while let Some((ch, v)) = rx.recv().await {
        push_pending(&mut order, &mut pending, ch, v);
        let deadline = tokio::time::sleep(FLUSH_INTERVAL);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => break,
                next = rx.recv() => match next {
                    Some((ch, v)) => push_pending(&mut order, &mut pending, ch, v),
                    None => break,
                },
            }
        }
        let targets = sinks.read().clone();
        for ch in order.drain(..) {
            if let Some(items) = pending.remove(ch) {
                for s in &targets {
                    s.push(ch, &items);
                }
            }
        }
    }
}

fn push_pending(
    order: &mut Vec<&'static str>,
    pending: &mut HashMap<&'static str, Vec<Value>>,
    ch: &'static str,
    v: Value,
) {
    let entry = pending.entry(ch).or_insert_with(|| {
        order.push(ch);
        Vec::new()
    });
    entry.push(v);
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    #[derive(Default)]
    struct Collect(Mutex<Vec<(String, usize)>>);
    impl PushSink for Collect {
        fn push(&self, channel: &str, items: &[Value]) {
            self.0.lock().push((channel.to_string(), items.len()));
        }
    }

    #[tokio::test]
    async fn coalesces_bursts_per_channel() {
        let ev = Events::new();
        let sink = Arc::new(Collect::default());
        ev.add_sink(sink.clone());
        for i in 0..100 {
            ev.emit("pty:data", i);
        }
        ev.emit("ai:event", "x");
        tokio::time::sleep(Duration::from_millis(80)).await;
        let got = sink.0.lock().clone();
        assert_eq!(got, vec![("pty:data".to_string(), 100), ("ai:event".to_string(), 1)]);
    }
}
