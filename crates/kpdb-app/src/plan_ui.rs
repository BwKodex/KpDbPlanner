//! Import and sync in the app (#48): the state and commands behind the
//! review panel. See the module docs of `connections`, `sections`,
//! `restore` and the sections below.

use std::sync::{Arc, RwLock};

use crate::connections::{Connections, KeychainSecrets, SecretStore};
use crate::AppCore;

/// The keychain service name entries are stored under.
pub const KEYCHAIN_SERVICE: &str = "KpDbPlanner";

/// State owned by this feature, held inside [`AppCore`].
pub struct PlanHost {
    secrets: RwLock<Arc<dyn SecretStore>>,
}

impl PlanHost {
    pub(crate) fn new() -> PlanHost {
        PlanHost {
            secrets: RwLock::new(Arc::new(KeychainSecrets::new(KEYCHAIN_SERVICE))),
        }
    }
}

impl AppCore {
    /// Replace the secret store (tests use an in-memory one).
    pub fn set_secret_store(&self, store: Arc<dyn SecretStore>) {
        *self.plans.secrets.write().unwrap() = store;
    }

    /// The connection manager over the app settings and the keychain.
    pub fn connections(&self) -> Connections {
        Connections::new(
            self.extras.settings.clone(),
            self.plans.secrets.read().unwrap().clone(),
        )
    }
}
