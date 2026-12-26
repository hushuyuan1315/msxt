use crate::{error::Result, security::Security};
use std::sync::{Arc, Mutex};
use rusqlite::Connection;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub jwt_secret: String,
    pub security: Security,
}

impl AppState {
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self
            .db
            .lock()
            .map_err(|_| crate::error::AppError::Internal("数据库连接已锁定".into()))?;
        f(&conn)
    }
}
