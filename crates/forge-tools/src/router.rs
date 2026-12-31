use super::*;

/// Routes `tool.execute` calls to per-session gateways so several sessions can share
/// one Pi Runtime while each has its own policy/scope/run binding.
pub struct SessionToolRouter {
    gateways: Mutex<HashMap<String, Arc<ToolGateway>>>,
}

impl Default for SessionToolRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionToolRouter {
    pub fn new() -> Self {
        Self {
            gateways: Mutex::new(HashMap::new()),
        }
    }

    /// Register a session gateway without replacing an existing owner. A
    /// duplicate registration means another run still owns that session.
    pub fn register(&self, session_id: &str, gateway: Arc<ToolGateway>) -> Result<(), String> {
        let mut gateways = self.gateways.lock().unwrap();
        if gateways.contains_key(session_id) {
            return Err(format!(
                "session {session_id} already has a registered tool gateway"
            ));
        }
        gateways.insert(session_id.to_string(), gateway);
        Ok(())
    }

    /// Atomically replace the gateway bound to an idle reusable Pi session (e.g. across
    /// warm verification retries or isolated workspace slots).
    pub fn rebind(&self, session_id: &str, gateway: Arc<ToolGateway>) {
        self.gateways
            .lock()
            .unwrap()
            .insert(session_id.to_string(), gateway);
    }

    pub fn unregister(&self, session_id: &str) {
        self.gateways.lock().unwrap().remove(session_id);
    }

    /// Remove only if the registered gateway is still this exact instance.
    /// Stale cleanup from an older run must not remove a new owner's route.
    pub fn unregister_if(&self, session_id: &str, gateway: &Arc<ToolGateway>) -> bool {
        let mut gateways = self.gateways.lock().unwrap();
        let owned = gateways
            .get(session_id)
            .map(|current| Arc::ptr_eq(current, gateway))
            .unwrap_or(false);
        if owned {
            gateways.remove(session_id);
        }
        owned
    }
}

#[async_trait]
impl ToolHandler for SessionToolRouter {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult {
        let gateway = self
            .gateways
            .lock()
            .unwrap()
            .get(&params.session_id)
            .cloned();
        match gateway {
            Some(gateway) => gateway.execute(params).await,
            None => ToolExecuteResult::failure(
                "SESSION_NOT_FOUND",
                format!(
                    "no tool gateway registered for session {}",
                    params.session_id
                ),
            ),
        }
    }
}
