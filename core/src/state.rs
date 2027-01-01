//! Save states: the whole machine, including the disks in its drives.

use crate::{Bus, Machine};
use bincode::Options;
use m68k::{CpuCore, CpuType};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"X68KRS\0\x01";
/// Used only while a hard disk is attached. Its changes follow the body.
const MAGIC_HDD: &[u8; 8] = b"X68KRS\0\x02";
/// Used while more than slot 0 is attached.
const MAGIC_HDDS: &[u8; 8] = b"X68KRS\0\x03";
/// Used while a SCSI disk is attached and no SASI disk is.
const MAGIC_SCSI: &[u8; 8] = b"X68KRS\0\x04";
/// Used while one SASI disk and a SCSI disk are attached.
const MAGIC_HDD_SCSI: &[u8; 8] = b"X68KRS\0\x05";
/// Used while several SASI disks and a SCSI disk are attached.
const MAGIC_HDDS_SCSI: &[u8; 8] = b"X68KRS\0\x06";
const LIMIT: u64 = 64 << 20;
const HDD_LIMIT: u64 = 80 << 20;
const HDDS_LIMIT: u64 = 1 << 30;

#[derive(Debug, PartialEq, Eq)]
pub enum StateError {
    /// Not a save state, or one from an incompatible version.
    Format,
    /// Saved with a different IPL ROM.
    OtherRom,
    Corrupt,
    /// Saved with a different hard disk, or with one that is not attached.
    OtherDisk,
}

#[derive(Serialize, Deserialize)]
struct Snapshot<C, B> {
    rom: u64,
    clock_mhz: i32,
    ram_size: u32,
    clk_used: i32,
    elapsed: u64,
    frames: u64,
    cpu: C,
    bus: B,
}

/// Serializes byte vectors in one piece.
pub(crate) mod bytes {
    use serde::{Deserializer, Serializer, de};

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        struct V;
        impl de::Visitor<'_> for V {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E>(self, v: &[u8]) -> Result<Vec<u8>, E> {
                Ok(v.to_vec())
            }
        }
        d.deserialize_bytes(V)
    }
}

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(LIMIT)
}

fn hdd_codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(HDD_LIMIT)
}

fn hdds_codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(HDDS_LIMIT)
}

fn section(b: &[u8]) -> Result<(&[u8], &[u8]), StateError> {
    let (len, rest) = b.split_first_chunk::<4>().ok_or(StateError::Corrupt)?;
    rest.split_at_checked(u32::from_le_bytes(*len) as usize)
        .ok_or(StateError::Corrupt)
}

enum Restore {
    One(crate::sasi::Saved, crate::sasi::Changes),
    Many(crate::sasi::SavedMany, Vec<(usize, crate::sasi::Changes)>),
}

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

impl Machine {
    pub fn save_state(&self) -> Vec<u8> {
        let snap = Snapshot {
            rom: fnv(&self.bus.ipl),
            clock_mhz: self.clock_mhz,
            ram_size: self.ram_size,
            clk_used: self.clk_used,
            elapsed: self.elapsed,
            frames: self.frames,
            cpu: &self.cpu,
            bus: &self.bus,
        };
        let body = codec().serialize(&snap).expect("serializable state");
        let ram = &self.bus.ram;
        let used = ram.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        let hdd = self.bus.sasi.save();
        let hdds = self.bus.sasi.save_many();
        let scsi = self.bus.scsi.save();
        let mut out = match (hdd.is_some(), hdds.is_some(), scsi.is_some()) {
            (false, false, false) => MAGIC,
            (true, false, false) => MAGIC_HDD,
            (false, true, false) => MAGIC_HDDS,
            (false, false, true) => MAGIC_SCSI,
            (true, false, true) => MAGIC_HDD_SCSI,
            (false, true, true) => MAGIC_HDDS_SCSI,
            _ => MAGIC,
        }
        .to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if let Some(h) = hdd {
            let h = hdd_codec().serialize(&h).expect("serializable state");
            out.extend((h.len() as u32).to_le_bytes());
            out.extend(h);
        } else if let Some(h) = hdds {
            let h = hdds_codec().serialize(&h).expect("serializable state");
            out.extend((h.len() as u32).to_le_bytes());
            out.extend(h);
        }
        if let Some(h) = scsi {
            let h = hdds_codec().serialize(&h).expect("serializable state");
            out.extend((h.len() as u32).to_le_bytes());
            out.extend(h);
        }
        out.extend_from_slice(&ram[..used]);
        out
    }

    /// Restores a saved state. The machine is unchanged on error.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        let kind = if data.starts_with(MAGIC_HDDS_SCSI) {
            MAGIC_HDDS_SCSI
        } else if data.starts_with(MAGIC_HDD_SCSI) {
            MAGIC_HDD_SCSI
        } else if data.starts_with(MAGIC_SCSI) {
            MAGIC_SCSI
        } else if data.starts_with(MAGIC_HDDS) {
            MAGIC_HDDS
        } else if data.starts_with(MAGIC_HDD) {
            MAGIC_HDD
        } else {
            MAGIC
        };
        let with_hdd = kind == MAGIC_HDD || kind == MAGIC_HDD_SCSI;
        let with_hdds = kind == MAGIC_HDDS || kind == MAGIC_HDDS_SCSI;
        let with_scsi = kind == MAGIC_SCSI || kind == MAGIC_HDD_SCSI || kind == MAGIC_HDDS_SCSI;
        let rest = data.strip_prefix(kind).ok_or(StateError::Format)?;
        let (body, mut ram) = section(rest)?;
        let mut hdd = None;
        let mut hdds = None;
        let mut scsi = None;
        if with_hdd {
            let (h, r) = section(ram)?;
            ram = r;
            let h: crate::sasi::Saved = hdd_codec()
                .deserialize(h)
                .map_err(|_| StateError::Corrupt)?;
            hdd = Some(h);
        } else if with_hdds {
            let (h, r) = section(ram)?;
            ram = r;
            let h: crate::sasi::SavedMany = hdds_codec()
                .deserialize(h)
                .map_err(|_| StateError::Corrupt)?;
            hdds = Some(h);
        }
        if with_scsi {
            let (h, r) = section(ram)?;
            ram = r;
            let h: crate::scsi::Saved = hdds_codec()
                .deserialize(h)
                .map_err(|_| StateError::Corrupt)?;
            scsi = Some(h);
        }
        let s: Snapshot<CpuCore, Bus> =
            codec().deserialize(body).map_err(|_| StateError::Corrupt)?;
        if s.rom != fnv(&self.bus.ipl) {
            return Err(StateError::OtherRom);
        }
        let cpu_ok = match s.cpu.cpu_type {
            CpuType::M68000 => {
                s.cpu.address_mask == 0x00ff_ffff && s.cpu.is_pre_68020 && !s.cpu.has_pmmu
            }
            CpuType::M68030 => !s.cpu.is_pre_68020,
            CpuType::M68040 => {
                s.cpu.address_mask == 0xffff_ffff && !s.cpu.is_pre_68020 && s.cpu.has_pmmu
            }
            _ => false,
        };
        let ok = cpu_ok
            && s.cpu.prefetch_count <= 2
            && (1..=100).contains(&s.clock_mhz)
            && (0..100).contains(&s.clk_used)
            && (0x100000..=crate::bus::RAM_SIZE as u32).contains(&s.ram_size)
            && s.elapsed < 1 << 60
            && s.frames < 1 << 60;
        if !ok {
            return Err(StateError::Corrupt);
        }
        let hdd = match (hdd, hdds) {
            (Some(h), _) if !self.bus.sasi.same_disk(&h) => return Err(StateError::OtherDisk),
            (Some(h), _) => {
                let changes = self.bus.sasi.accepts(&h).ok_or(StateError::Corrupt)?;
                Some(Restore::One(h, changes))
            }
            (_, Some(h)) if !self.bus.sasi.same_many(&h) => return Err(StateError::OtherDisk),
            (_, Some(h)) => {
                let changes = self.bus.sasi.accepts_many(&h).ok_or(StateError::Corrupt)?;
                Some(Restore::Many(h, changes))
            }
            // A state from before the drives were attached would not know them.
            _ if self.bus.sasi.any() => return Err(StateError::OtherDisk),
            _ => None,
        };
        let scsi = match scsi {
            Some(h) if !self.bus.scsi.same(&h) => return Err(StateError::OtherDisk),
            Some(h) => Some(self.bus.scsi.accepts(&h).ok_or(StateError::Corrupt)?),
            None if self.bus.scsi.any() => return Err(StateError::OtherDisk),
            None => None,
        };
        if !self.bus.adopt(s.bus, ram) {
            return Err(StateError::Corrupt);
        }
        match hdd {
            Some(Restore::One(h, changes)) => self.bus.sasi.restore(h, &changes),
            Some(Restore::Many(h, changes)) => self.bus.sasi.restore_many(h, &changes),
            None => {}
        }
        if let Some(changes) = scsi {
            self.bus.scsi.restore(&changes);
        }
        self.cpu = s.cpu;
        self.bus.addr_32bit = self.cpu.cpu_type == CpuType::M68040;
        self.clock_mhz = s.clock_mhz;
        self.ram_size = s.ram_size;
        self.clk_used = s.clk_used;
        self.elapsed = s.elapsed;
        self.frames = s.frames;
        self.since_reset = 1;
        self.loader.forget();
        Ok(())
    }
}

/// Serializes arrays longer than serde's limit of 32.
pub(crate) mod array {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<T: Serialize, S: Serializer, const N: usize>(
        v: &[T; N],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v[..].serialize(s)
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[T; N], D::Error> {
        Vec::<T>::deserialize(d)?
            .try_into()
            .map_err(|_| D::Error::custom("wrong array length"))
    }
}
