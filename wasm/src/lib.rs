//! Plain C exports for the browser frontend. One machine per module instance.

use std::cell::RefCell;
use x68k_core::Machine;

#[derive(Default)]
struct State {
    staging: Vec<u8>,
    out: Vec<u8>,
    ipl: Vec<u8>,
    cgrom: Vec<u8>,
    machine: Option<Machine>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

fn machine<R: Default>(f: impl FnOnce(&mut Machine) -> R) -> R {
    with(|s| s.machine.as_mut().map(f).unwrap_or_default())
}

/// Reserve `len` bytes for the host to fill before a load call.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_alloc(len: usize) -> *mut u8 {
    with(|s| {
        s.staging = vec![0; len];
        s.staging.as_mut_ptr()
    })
}

/// kind: 0 = IPL ROM, 1 = CGROM.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_load_rom(kind: u32) {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        if kind == 0 {
            s.ipl = data
        } else {
            s.cgrom = data
        }
    })
}

/// Returns 0 on success, 1 for a bad IPL ROM, 2 for a bad CGROM.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_create(now: f64) -> u32 {
    with(|s| match Machine::new(&s.ipl, &s.cgrom) {
        Ok(mut m) => {
            m.set_time(now as i64);
            s.machine = Some(m);
            0
        }
        Err(x68k_core::Error::BadIpl(_)) => 1,
        Err(x68k_core::Error::BadCgrom(_)) => 2,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_insert_disk(drive: usize) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine
            .as_mut()
            .is_some_and(|m| m.insert_disk(drive, &data, false)) as u32
    })
}

/// Checks the staged bytes without consuming them.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_disk_supported() -> u32 {
    with(|s| x68k_core::fdc::is_supported(&s.staging) as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_reset() {
    machine(Machine::reset)
}

/// Boots a staged NetBSD/x68k ELF kernel directly in MC68040 mode.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_boot_kernel(bootdev: u32, boothowto: u32) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine
            .as_mut()
            .is_some_and(|m| m.boot_netbsd_elf(&data, bootdev, boothowto)) as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_run_frame() {
    machine(Machine::run_frame)
}

/// Skips drawing when 0, for frames that will not be shown.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_render(on: u32) {
    machine(|m| m.render = on != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_frame_seconds() -> f64 {
    machine(|m| m.frame_seconds())
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_key(code: u32, down: u32) {
    machine(|m| m.key(code as u8, down != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_width() -> usize {
    machine(|m| m.framebuffer().1)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_height() -> usize {
    machine(|m| m.framebuffer().2)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_framebuffer() -> usize {
    machine(|m| m.framebuffer().0.as_ptr() as usize)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_audio(on: u32) {
    machine(|m| m.set_audio(on != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_sample_rate() -> u32 {
    x68k_core::sound::SAMPLE_RATE
}

/// Pointer to interleaved stereo i16 samples generated since the last clear.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_audio() -> usize {
    machine(|m| m.bus.mixer.buf.as_ptr() as usize)
}

/// Number of i16 values available at `x68k_audio`.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_audio_len() -> usize {
    machine(|m| m.bus.mixer.buf.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_audio_clear() {
    machine(|m| m.bus.mixer.buf.clear())
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_eject_disk(drive: usize) {
    machine(|m| m.eject_disk(drive))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_has_disk(drive: usize) -> u32 {
    machine(|m| m.bus.fdc.fdd.drives.get(drive).is_some_and(|d| d.is_some()) as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_joystick(port: usize, bits: u32) {
    machine(|m| m.joystick(port, bits as u8))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_mouse_move(dx: i32, dy: i32) {
    machine(|m| m.mouse_move(dx, dy))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_mouse_buttons(bits: u32) {
    machine(|m| m.mouse_buttons(bits as u8))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_cpu_kind() -> u32 {
    machine(|m| m.cpu_kind())
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_cpu_68030(on: u32) {
    machine(|m| m.set_cpu_68030(on != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_cpu_68040(on: u32) {
    machine(|m| m.set_cpu_68040(on != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_clock_mhz() -> u32 {
    machine(|m| m.clock_mhz.max(0) as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_ram_mb() -> u32 {
    machine(|m| ((m.ram_size as usize + m.bus.ext_ram.len()) >> 20) as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_clock_mhz(mhz: u32) {
    machine(|m| m.clock_mhz = (mhz as i32).clamp(1, 50))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_ram_mb(mb: u32) {
    machine(|m| {
        let main_mb = mb.clamp(1, 12);
        let size = main_mb << 20;
        m.ram_size = size;
        m.bus.set_ram_size(size);
        if m.bus.addr_32bit {
            let ext_mb = mb.saturating_sub(12).min(64) as usize;
            m.bus.ext_ram = if ext_mb > 0 { vec![0; ext_mb << 20] } else { Vec::new() };
        }
        m.reset();
    })
}

/// Bitmask of disk activity since the last poll: bit 0 FDD, 1 SASI, 2 SCSI.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_disk_activity() -> u32 {
    machine(|m| m.take_disk_activity() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_net_set_enabled(on: u32) {
    machine(|m| m.net_set_enabled(on != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_net_set_mac(b0: u32, b1: u32, b2: u32, b3: u32, b4: u32, b5: u32) {
    machine(|m| m.net_set_mac([b0 as u8, b1 as u8, b2 as u8, b3 as u8, b4 as u8, b5 as u8]))
}

/// Copies the next outbound Ethernet frame into the output buffer and returns its length (0 if none).
#[unsafe(no_mangle)]
pub extern "C" fn x68k_net_pop_tx() -> usize {
    output(|m| m.net_pop_tx().unwrap_or_default())
}

/// Delivers the staged inbound Ethernet frame to the Neptune-X NIC.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_net_push_rx() {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        if let Some(m) = s.machine.as_mut() {
            m.net_push_rx(data);
        }
    })
}

/// Replaces the font ROM of the running machine with the staged bytes.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_font() -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine
            .as_mut()
            .is_some_and(|m| m.set_font(&data).is_ok()) as u32
    })
}

fn output(f: impl FnOnce(&mut Machine) -> Vec<u8>) -> usize {
    with(|s| {
        s.out = s.machine.as_mut().map(f).unwrap_or_default();
        s.out.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_blank_disk() -> usize {
    with(|s| {
        s.out = x68k_core::fdc::blank_disk();
        s.out.len()
    })
}

/// Bytes produced by the last `x68k_save_state`, `x68k_export_disk` or
/// `x68k_blank_disk`.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_output() -> *const u8 {
    with(|s| s.out.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_save_state() -> usize {
    output(|m| m.save_state())
}

/// Loads the staged state. Returns 0 on success, 1 for an unknown format,
/// 2 for a state from another IPL ROM, 3 for corrupt data, 4 for a state
/// saved with a different hard disk.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_load_state() -> u32 {
    use x68k_core::StateError::*;
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        match s.machine.as_mut().map(|m| m.load_state(&data)) {
            Some(Ok(())) => 0,
            Some(Err(Format)) => 1,
            Some(Err(OtherRom)) => 2,
            Some(Err(OtherDisk)) => 4,
            _ => 3,
        }
    })
}

/// Bit 0: the inserted disk was written. Bit 1: the ejected disk was written.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_disk_dirty(drive: usize) -> u32 {
    machine(|m| {
        let f = &m.bus.fdc.fdd;
        let dirty = |d: Option<&Option<x68k_core::fdc::Disk>>| {
            d.and_then(Option::as_ref).is_some_and(|d| d.dirty) as u32
        };
        dirty(f.drives.get(drive)) | dirty(f.ejected.get(drive)) << 1
    })
}

/// Exports the inserted disk, or with `ejected` the one last taken out.
/// Clears its dirty mark.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_export_disk(drive: usize, ejected: u32) -> usize {
    output(|m| {
        let f = &mut m.bus.fdc.fdd;
        if drive >= 4 {
            return Vec::new();
        }
        if ejected != 0 {
            return f.ejected[drive]
                .take()
                .map(|d| d.export())
                .unwrap_or_default();
        }
        f.drives[drive].as_mut().map_or_else(Vec::new, |d| {
            d.dirty = false;
            d.export()
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_set_fast_load(on: u32) {
    machine(|m| m.set_fast_load(on != 0))
}

/// Nonzero while the machine loads in silence and may run ahead.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_hurrying() -> u32 {
    machine(|m| m.hurrying() as u32)
}

/// Runs a frame without drawing it or synthesizing its sound.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_skip_frame() {
    machine(Machine::skip_frame)
}

/// Attaches the staged HDF image to the next free SASI slot.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_attach_hdd() -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine.as_mut().is_some_and(|m| m.attach_hdd(data)) as u32
    })
}

/// Attaches the staged HDF image to SASI slot `slot`.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_attach_hdd_slot(slot: u32) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine
            .as_mut()
            .is_some_and(|m| m.attach_hdd_slot(slot as usize, data)) as u32
    })
}

/// Attaches the staged HDS image to the next free SCSI ID.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_attach_scsi() -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine.as_mut().is_some_and(|m| m.attach_scsi(data)) as u32
    })
}

/// Attaches the staged HDS image to SCSI ID `id`.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_attach_scsi_id(id: u32) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        s.machine
            .as_mut()
            .is_some_and(|m| m.attach_scsi_id(id as usize, data)) as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_scsi_supported(len: usize) -> u32 {
    x68k_core::scsi::is_supported(len) as u32
}

fn scsi_mut(m: &mut Machine, id: usize) -> Option<&mut x68k_core::scsi::Disk> {
    m.bus.scsi.disks.get_mut(id).and_then(Option::as_mut)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_scsi_apply(id: u32) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        let Some(d) = s.machine.as_mut().and_then(|m| scsi_mut(m, id as usize)) else {
            return 0;
        };
        let Some(c) = x68k_core::sasi::decode(&data, d.data.len()) else {
            return 0;
        };
        d.set_changes(&c, false);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_scsi_dirty(id: u32) -> u32 {
    machine(|m| {
        m.bus
            .scsi
            .disks
            .get(id as usize)
            .and_then(Option::as_ref)
            .is_some_and(|d| d.is_dirty()) as u32
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_scsi_changes(id: u32) -> usize {
    output(|m| {
        scsi_mut(m, id as usize)
            .map(|d| x68k_core::sasi::encode(&d.take_pending()))
            .unwrap_or_default()
    })
}

/// Size of a newly created SCSI disk.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_scsi_blank_size() -> usize {
    x68k_core::scsi::BLANK_SIZE
}

/// Size of a newly created hard disk.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_blank_size() -> usize {
    x68k_core::sasi::BLANK_SIZE
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_supported(len: usize) -> u32 {
    x68k_core::sasi::is_supported(len) as u32
}

fn hdd_mut(m: &mut Machine, slot: usize) -> Option<&mut x68k_core::sasi::HardDisk> {
    m.bus.sasi.disks.get_mut(slot).and_then(Option::as_mut)
}

/// Applies the staged changes to slot 0 without marking them dirty.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_apply() -> u32 {
    x68k_hdd_apply_slot(0)
}

/// Applies the staged changes to `slot` without marking them dirty.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_apply_slot(slot: u32) -> u32 {
    with(|s| {
        let data = std::mem::take(&mut s.staging);
        let Some(d) = s.machine.as_mut().and_then(|m| hdd_mut(m, slot as usize)) else {
            return 0;
        };
        let Some(c) = x68k_core::sasi::decode(&data, d.data.len()) else {
            return 0;
        };
        d.set_changes(&c, false);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_dirty() -> u32 {
    x68k_hdd_dirty_slot(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_dirty_slot(slot: u32) -> u32 {
    machine(|m| {
        m.bus
            .sasi
            .disks
            .get(slot as usize)
            .and_then(Option::as_ref)
            .is_some_and(|d| d.is_dirty()) as u32
    })
}

/// Chunks written since the last call, as 4-byte indices and contents.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_changes() -> usize {
    x68k_hdd_changes_slot(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn x68k_hdd_changes_slot(slot: u32) -> usize {
    output(|m| {
        hdd_mut(m, slot as usize)
            .map(|d| x68k_core::sasi::encode(&d.take_pending()))
            .unwrap_or_default()
    })
}

/// Frees the output buffer after a large transfer.
#[unsafe(no_mangle)]
pub extern "C" fn x68k_release_output() {
    with(|s| s.out = Vec::new())
}
