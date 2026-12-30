//! Watches disk and sound activity so the host can hurry through loading.

/// Disk bytes moved per time slice when fast loading is on.
pub const FAST_DISK_BYTES: u32 = 32;

/// Frames the power-on checks may take before the first disk access.
const BOOT: u32 = 150;
/// Frames without disk access that still count as loading.
const HOLD: u32 = 40;
/// The same while booting on a text console, where drivers take their time.
const BOOT_HOLD: u32 = 220;
/// Frames of silence required before hurrying, to bridge rests in music.
const QUIET: u32 = 30;
/// Frames after user input during which the machine keeps its normal pace.
const INPUT: u32 = 30;

#[derive(Default)]
pub(crate) struct Loader {
    pub on: bool,
    /// Frames left in the current stretch of loading.
    busy: u32,
    quiet: u32,
    calm: u32,
    /// Bytes moved in the current stretch.
    moved: u32,
    /// Whether this stretch began at power-on or reset.
    booting: bool,
}

impl Loader {
    pub fn set(&mut self, on: bool) {
        self.on = on;
    }

    pub fn boot(&mut self, has_disk: bool) {
        *self = Self {
            on: self.on,
            busy: if has_disk { BOOT } else { 0 },
            quiet: QUIET,
            calm: INPUT,
            booting: has_disk,
            ..Self::default()
        };
    }

    pub fn forget(&mut self) {
        *self = Self {
            on: self.on,
            calm: INPUT,
            ..Self::default()
        };
    }

    pub fn input(&mut self) {
        self.calm = 0;
        self.settle();
    }

    /// Ends the boot phase once the user or the sound takes over.
    fn settle(&mut self) {
        if self.booting {
            self.booting = false;
            self.busy = self.busy.min(HOLD);
        }
    }

    /// `console` tells whether only a text screen is shown.
    pub fn frame(&mut self, bytes: u32, audible: bool, console: bool) {
        if audible {
            self.settle();
        }
        self.quiet = if audible {
            0
        } else {
            self.quiet.saturating_add(1)
        };
        self.calm = self.calm.saturating_add(1);
        if bytes > 0 {
            self.busy = if self.booting && console {
                BOOT_HOLD
            } else {
                HOLD
            };
            self.moved = self.moved.saturating_add(bytes);
        } else if self.busy > 0 {
            if self.moved > 0 && !console {
                self.busy = self.busy.min(HOLD);
            }
            self.busy -= 1;
            if self.busy == 0 {
                self.moved = 0;
                self.booting = false;
            }
        }
    }

    /// Whether the machine is loading in silence and may run ahead.
    /// A single sector, such as a save, is not worth hurrying.
    pub fn hurrying(&self) -> bool {
        self.on
            && self.busy > 0
            && (self.booting || self.moved >= 4096)
            && self.quiet >= QUIET
            && self.calm >= INPUT
    }
}
