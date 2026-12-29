//! Gives the engine to IBus.

use zbus::{ObjectPath, fdo, interface};

use super::ENGINE_PATH;

pub struct Factory;

#[interface(name = "org.freedesktop.IBus.Factory")]
impl Factory {
    /// Always returns the same engine, so that the typed text stays when the user
    /// leaves the input method and comes back.
    fn create_engine(&self, _name: &str) -> fdo::Result<ObjectPath<'static>> {
        Ok(ObjectPath::from_static_str(ENGINE_PATH)?)
    }
}
