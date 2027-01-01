//! Settings file for the native frontend.
//!
//! `x68k.toml` in the current directory is read when it exists.
//! `--config` names another file. Paths inside the file are relative to it.

use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    media: Option<PathBuf>,
    saves: Option<PathBuf>,
    serve: Option<Serve>,
    floppy: Option<Vec<PathBuf>>,
    sasi: Option<Vec<PathBuf>>,
    scsi: Option<Vec<PathBuf>>,
    kernel: Option<PathBuf>,
    bootdev: Option<u32>,
    cpu: Option<u32>,
    ipl: Option<PathBuf>,
    clock: Option<u32>,
    ram: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Serve {
    host: Option<String>,
    port: Option<u16>,
}

/// Resolved settings. Missing fields keep the built-in defaults.
#[derive(Debug, Default)]
pub struct Config {
    pub media: Option<PathBuf>,
    pub saves: Option<PathBuf>,
    pub serve_host: Option<String>,
    pub serve_port: Option<u16>,
    pub floppy: Vec<PathBuf>,
    pub sasi: Vec<PathBuf>,
    pub scsi: Vec<PathBuf>,
    pub kernel: Option<PathBuf>,
    pub bootdev: Option<u32>,
    pub cpu: Option<u32>,
    pub ipl: Option<PathBuf>,
    pub clock: Option<u32>,
    pub ram: Option<u32>,
}

impl Config {
    /// Disks in the order the command line already uses: floppies, then SASI, then SCSI.
    pub fn disks(&self) -> Vec<PathBuf> {
        self.floppy
            .iter()
            .chain(&self.sasi)
            .chain(&self.scsi)
            .cloned()
            .collect()
    }
}

/// Load `--config` when given, otherwise `x68k.toml` if that file exists.
pub fn load(explicit: Option<&Path>) -> Result<Config, String> {
    let path = match explicit {
        Some(path) => path.to_path_buf(),
        None => {
            let path = PathBuf::from("x68k.toml");
            if !path.is_file() {
                return Ok(Config::default());
            }
            path
        }
    };
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file: File = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let config = Config {
        media: file.media.map(|p| resolve(base, p)),
        saves: file.saves.map(|p| resolve(base, p)),
        serve_host: file.serve.as_ref().and_then(|s| s.host.clone()),
        serve_port: file.serve.as_ref().and_then(|s| s.port),
        floppy: resolve_all(base, file.floppy),
        sasi: resolve_all(base, file.sasi),
        scsi: resolve_all(base, file.scsi),
        kernel: file.kernel.map(|p| resolve(base, p)),
        bootdev: file.bootdev,
        cpu: file.cpu,
        ipl: file.ipl.map(|p| resolve(base, p)),
        clock: file.clock,
        ram: file.ram,
    };
    if let Some(cpu) = config.cpu
        && !matches!(cpu, 68000 | 68030 | 68040)
    {
        return Err(format!("{}: cpu must be 68000, 68030, or 68040", path.display()));
    }
    if let Some(mhz) = config.clock
        && !(1..=50).contains(&mhz)
    {
        return Err(format!("{}: clock must be 1-50 (MHz)", path.display()));
    }
    if let Some(mb) = config.ram
        && !(1..=12).contains(&mb)
    {
        return Err(format!("{}: ram must be 1-12 (MB)", path.display()));
    }
    if config.serve_port == Some(0) {
        return Err(format!("{}: serve.port must be 1-65535", path.display()));
    }
    if config.floppy.len() > 2 {
        return Err(format!("{}: only two floppy disks", path.display()));
    }
    if config.sasi.len() > x68k_core::sasi::SLOTS {
        return Err(format!("{}: only 16 hard disks", path.display()));
    }
    if config.scsi.len() > x68k_core::scsi::IDS {
        return Err(format!("{}: only 7 SCSI disks", path.display()));
    }
    check_ext(&path, &config.sasi, "hdf")?;
    check_ext(&path, &config.scsi, "hds")?;
    for disk in &config.floppy {
        let ext = disk.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("hdf") || ext.eq_ignore_ascii_case("hds") {
            return Err(format!("{}: {} is not a floppy image", path.display(), disk.display()));
        }
    }
    Ok(config)
}

fn resolve(base: &Path, path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn resolve_all(base: &Path, paths: Option<Vec<PathBuf>>) -> Vec<PathBuf> {
    paths.unwrap_or_default().into_iter().map(|p| resolve(base, p)).collect()
}

fn check_ext(config: &Path, paths: &[PathBuf], want: &str) -> Result<(), String> {
    for path in paths {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case(want) {
            return Err(format!("{}: {} is not a .{want} image", config.display(), path.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("x68k-config-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x68k.toml");
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn missing_named_file_is_an_error() {
        let path = std::env::temp_dir().join("x68k-config-missing.toml");
        let _ = fs::remove_file(&path);
        assert!(load(Some(&path)).is_err());
    }

    #[test]
    fn paths_are_relative_to_the_config_file() {
        let path = write(
            "paths",
            r#"
media = "roms"
saves = "saves"
floppy = ["disk.xdf"]
sasi = ["hd.hdf"]
scsi = ["boot.hds"]

[serve]
host = "127.0.0.1"
port = 9000
"#,
        );
        let config = load(Some(&path)).unwrap();
        let dir = path.parent().unwrap();
        assert_eq!(config.media.as_deref(), Some(dir.join("roms").as_path()));
        assert_eq!(config.saves.as_deref(), Some(dir.join("saves").as_path()));
        assert_eq!(config.floppy, [dir.join("disk.xdf")]);
        assert_eq!(config.sasi, [dir.join("hd.hdf")]);
        assert_eq!(config.scsi, [dir.join("boot.hds")]);
        assert_eq!(config.serve_host.as_deref(), Some("127.0.0.1"));
        assert_eq!(config.serve_port, Some(9000));
        assert_eq!(config.disks().len(), 3);
    }

    #[test]
    fn rejects_unknown_keys_and_wrong_extensions() {
        let path = write("bad", "volume = 1\n");
        assert!(load(Some(&path)).is_err());
        let path = write("bad-clock", "clock = 0\n");
        assert!(load(Some(&path)).is_err());
        let path = write("bad-ram", "ram = 64\n");
        assert!(load(Some(&path)).is_err());
        let path = write("ext", "sasi = [\"disk.xdf\"]\n");
        assert!(load(Some(&path)).unwrap_err().contains(".hdf"));
    }

    #[test]
    fn loads_kernel_clock_and_ram() {
        let path = write(
            "kernel",
            r#"
kernel = "netbsd-GENERIC"
bootdev = 0xa1100204
clock = 16
ram = 12
scsi = ["netbsd.hds"]
"#,
        );
        let config = load(Some(&path)).unwrap();
        let dir = path.parent().unwrap();
        assert_eq!(config.kernel.as_deref(), Some(dir.join("netbsd-GENERIC").as_path()));
        assert_eq!(config.bootdev, Some(0xa110_0204));
        assert_eq!(config.clock, Some(16));
        assert_eq!(config.ram, Some(12));
    }
}
