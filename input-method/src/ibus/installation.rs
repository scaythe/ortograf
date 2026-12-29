//! Declares the input method to the IBus of GNOME, for the current user.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use super::{BUS_NAME, ENGINE_NAME};

const SERVICE: &str = "org.freedesktop.IBus.session.GNOME.service";
const SYSTEM_COMPONENTS: &str = "/usr/share/ibus/component";

/// What the user has to do after the first installation.
pub const NEXT_STEP: &str =
    "If it is not there yet, add \"ortograf\" to the French input sources of GNOME.";

/// Makes IBus run a program with some arguments, and restarts IBus when it is
/// running.
pub fn install(program: &Path, arguments: &[&str]) -> Result<()> {
    let components = find_components_directory()?;
    let component = describe_component(program, arguments)?;
    let service = describe_service(&components)?;
    write_file(&components.join("ortograf.xml"), &component)?;
    write_file(&find_service_settings()?, &service)?;
    restart_ibus()
}

fn find_components_directory() -> Result<PathBuf> {
    let data = dirs::data_dir().context("no data directory for this user")?;
    Ok(data.join("ortograf/ibus"))
}

fn find_service_settings() -> Result<PathBuf> {
    let configuration = dirs::config_dir().context("no configuration directory for this user")?;
    Ok(configuration.join(format!("systemd/user/{SERVICE}.d/ortograf.conf")))
}

/// Fills in the author and the domain of the translations, even without
/// translations, because IBus logs an error for each one that is missing.
fn describe_component(program: &Path, arguments: &[&str]) -> Result<String> {
    let program = read_plain_path(program)?;
    let arguments = arguments.join(" ");
    let version = ortograf::VERSION;
    let description = ortograf::DESCRIPTION;
    let homepage = env!("CARGO_PKG_REPOSITORY");
    let author = env!("CARGO_PKG_AUTHORS");
    let license = env!("CARGO_PKG_LICENSE");
    Ok(format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<component>
  <name>{BUS_NAME}</name>
  <description>{description}</description>
  <exec>{program} {arguments}</exec>
  <version>{version}</version>
  <author>{author}</author>
  <license>{license}</license>
  <homepage>{homepage}</homepage>
  <textdomain></textdomain>
  <engines>
    <engine>
      <name>{ENGINE_NAME}</name>
      <longname>ortograf</longname>
      <description>{description}</description>
      <language>fr</language>
      <license>{license}</license>
      <layout>default</layout>
      <symbol>orto</symbol>
    </engine>
  </engines>
</component>
"#
    ))
}

/// Changes the service of IBus. With its default options, IBus reads a cache of
/// the system, which does not have the components of the user.
fn describe_service(components: &Path) -> Result<String> {
    let components = read_plain_path(components)?;
    Ok(format!(
        "[Service]
Environment=IBUS_COMPONENT_PATH={components}:{SYSTEM_COMPONENTS}
ExecStart=
ExecStart=/usr/bin/ibus-daemon --panel disable --cache=refresh
"
    ))
}

/// Returns a path that means the same thing in all the files, where the special
/// characters differ.
fn read_plain_path(path: &Path) -> Result<&str> {
    let text = path.to_str().context("the path is not in UTF-8")?;
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+@".contains(c);
    ensure!(
        text.chars().all(is_plain),
        "{text} has a character that the files of IBus and of systemd do not accept"
    );
    Ok(text)
}

fn write_file(path: &Path, text: &str) -> Result<()> {
    let directory = path.parent().context("the file has no directory")?;
    fs::create_dir_all(directory)?;
    fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// IBus only reads the files when it starts.
fn restart_ibus() -> Result<()> {
    run_systemctl(&["daemon-reload"])?;
    run_systemctl(&["try-restart", SERVICE])
}

fn run_systemctl(arguments: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .status()
        .context("cannot run systemctl")?;
    let arguments = arguments.join(" ");
    ensure!(status.success(), "systemctl --user {arguments} failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_component_runs_the_program_with_its_arguments() {
        let actual = describe_component(Path::new("/opt/ortograf"), &["method", "run"]).unwrap();

        assert!(actual.contains("<exec>/opt/ortograf method run</exec>"));
    }

    #[test]
    fn describe_component_has_the_fields_that_ibus_expects() {
        let actual = describe_component(Path::new("/opt/ortograf"), &[]).unwrap();

        assert!(actual.contains("<author>scaythe</author>"));
        assert!(actual.contains("<textdomain>"));
    }

    #[test]
    fn describe_component_refuses_a_path_with_a_space() {
        assert!(describe_component(Path::new("/my tools/ortograf"), &[]).is_err());
    }

    #[test]
    fn describe_service_keeps_the_components_of_the_system() {
        let actual = describe_service(Path::new("/data/ibus")).unwrap();

        assert!(actual.contains("IBUS_COMPONENT_PATH=/data/ibus:/usr/share/ibus/component\n"));
    }
}
