//! Domain-split API route handlers invoked by `crate::router`.

pub mod bizflow;
pub mod bugfix;
pub mod checkpoints;
pub mod env_health;
pub mod live_parity;
pub mod tlgp;
pub mod vdi;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::state::AppState;

/// Per-task request context holding the optional mutex guard so handlers can
/// release `task_lock_for(&task_id)` early before spawning blocking work.
pub(crate) struct TaskRouteCtx<'a> {
    pub state: &'a Arc<AppState>,
    pub method: &'a str,
    pub sub: &'a str,
    pub query: &'a HashMap<String, String>,
    pub body: &'a Value,
    pub tasks_dir: &'a PathBuf,
    pub task_id: &'a str,
    pub task_mu: &'a Arc<Mutex<()>>,
    pub guard: Option<OwnedMutexGuard<()>>,
    pub task: &'a mut Value,
    pub repo_path: &'a str,
}

impl<'a> TaskRouteCtx<'a> {
    pub fn release_lock(&mut self) {
        if let Some(g) = self.guard.take() {
            drop(g);
        }
    }
}
