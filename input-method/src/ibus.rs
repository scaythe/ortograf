//! The input method, as an engine of IBus.
//!
//! IBus starts the program, asks its [`factory`] for an [`engine`], then sends to
//! this engine the keys typed in the applications.

mod engine;
mod factory;
pub mod installation;
mod keys;
mod menu;
mod text;

use anyhow::Result;
use zbus::{block_on, connection};

use engine::Engine;
use factory::Factory;

const ENGINE_NAME: &str = "ortograf";
const BUS_NAME: &str = "org.freedesktop.IBus.Ortograf";
const FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
const ENGINE_PATH: &str = "/org/freedesktop/IBus/Engine/Ortograf";
/// Asks the "ibus" command for the address, because IBus has its own bus.
const ADDRESS: &str = "ibus:";

/// Answers IBus until it stops.
pub fn run() -> Result<()> {
    block_on(async {
        let connection = connection::Builder::address(ADDRESS)
            .serve_at(FACTORY_PATH, Factory)
            .serve_at(ENGINE_PATH, Engine::default())
            .name(BUS_NAME)
            .build()
            .await?;
        connection.closed().await;
        Ok(())
    })
}
