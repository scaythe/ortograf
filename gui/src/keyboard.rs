//! Presses keys in the other applications, through the RemoteDesktop portal.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{Context, Result};
use ashpd::WindowIdentifier;
use ashpd::desktop::remote_desktop::{
    DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions, SelectedDevices,
};
use ashpd::desktop::{PersistMode, Session};
use gtk::gdk::Key;
use gtk::glib::translate::IntoGlib;

/// A keyboard that sends its keys to the application that has the focus.
pub struct VirtualKeyboard {
    portal: RemoteDesktop,
    session: Session<RemoteDesktop>,
}

impl VirtualKeyboard {
    /// Asks the user for the permission, unless they already gave it.
    pub async fn connect(window: &adw::ApplicationWindow) -> Result<Self> {
        let portal = RemoteDesktop::new().await?;
        let session = portal.create_session(Default::default()).await?;
        let options = SelectDevicesOptions::default()
            .set_devices(DeviceType::KEYBOARD)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(read_permission()?.as_deref());
        portal.select_devices(&session, options).await?;
        let identifier = WindowIdentifier::from_native(window).await;
        let request = portal
            .start(&session, identifier.as_ref(), Default::default())
            .await?;
        save_permission(&request.response()?)?;
        Ok(Self { portal, session })
    }

    /// Presses Shift+Insert, which also pastes in the terminals, unlike Ctrl+V.
    pub async fn paste(&self) -> Result<()> {
        self.send(Key::Shift_L, KeyState::Pressed).await?;
        self.send(Key::Insert, KeyState::Pressed).await?;
        self.send(Key::Insert, KeyState::Released).await?;
        self.send(Key::Shift_L, KeyState::Released).await
    }

    async fn send(&self, key: Key, state: KeyState) -> Result<()> {
        let keysym = key.into_glib().cast_signed();
        self.portal
            .notify_keyboard_keysym(&self.session, keysym, state, Default::default())
            .await?;
        Ok(())
    }

    pub async fn disconnect(self) -> Result<()> {
        Ok(self.session.close().await?)
    }
}

/// Reads the token of the permission that the user gave before.
fn read_permission() -> Result<Option<String>> {
    match fs::read_to_string(find_permission_path()?) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        token => Ok(Some(token?)),
    }
}

/// Saves the token of the permission. A token only works once, and each session
/// gives the next one.
fn save_permission(devices: &SelectedDevices) -> Result<()> {
    let Some(token) = devices.restore_token() else {
        return Ok(());
    };
    let path = find_permission_path()?;
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    Ok(fs::write(path, token)?)
}

fn find_permission_path() -> Result<PathBuf> {
    let state = dirs::state_dir().context("no state directory for this user")?;
    Ok(state.join("ortograf/keyboard-permission"))
}
