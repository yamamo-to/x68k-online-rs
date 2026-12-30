//! Save states: the whole machine, including the disks in its drives.

use crate::{Bus, Machine};
use bincode::Options;
use m68k::{CpuCore, CpuType};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"X68KRS\0\x01";
const LIMIT: u64 = 64 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum StateError {
    /// Not a save state, or one from an incompatible version.
    Format,
    /// Saved with a different IPL ROM.
    OtherRom,
    Corrupt,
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
        let mut out = MAGIC.to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out.extend_from_slice(&ram[..used]);
        out
    }

    /// Restores a saved state. The machine is unchanged on error.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        let rest = data.strip_prefix(MAGIC).ok_or(StateError::Format)?;
        let (len, rest) = rest.split_first_chunk::<4>().ok_or(StateError::Corrupt)?;
        let (body, ram) = rest
            .split_at_checked(u32::from_le_bytes(*len) as usize)
            .ok_or(StateError::Corrupt)?;
        let s: Snapshot<CpuCore, Bus> =
            codec().deserialize(body).map_err(|_| StateError::Corrupt)?;
        if s.rom != fnv(&self.bus.ipl) {
            return Err(StateError::OtherRom);
        }
        let ok = s.cpu.cpu_type == CpuType::M68000
            && s.cpu.address_mask == self.cpu.address_mask
            && s.cpu.is_pre_68020
            && !s.cpu.has_pmmu
            && s.cpu.prefetch_count <= 2
            && (1..=100).contains(&s.clock_mhz)
            && (0..100).contains(&s.clk_used)
            && (0x100000..=crate::bus::RAM_SIZE as u32).contains(&s.ram_size)
            && s.elapsed < 1 << 60
            && s.frames < 1 << 60;
        if !ok || !self.bus.adopt(s.bus, ram) {
            return Err(StateError::Corrupt);
        }
        self.cpu = s.cpu;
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
