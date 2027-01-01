//! Interrupt arbitration and the I/O controller (irqh.c, ioc.c).

pub const AUTOVECTOR: u32 = u32::MAX;

/// Which device owns the pending level-1 request.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum IocSource {
    #[default]
    Fdc,
    Fdd,
    Hdd,
}

#[derive(Default, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Irq {
    pending: u8,
    pub ioc_source: IocSource,
    pub ioc_status: u8,
    pub ioc_vector: u8,
}

impl Irq {
    pub fn raise(&mut self, level: u8) {
        self.pending |= 1 << (level & 7);
    }

    pub fn clear(&mut self, level: u8) {
        self.pending &= !(1 << (level & 7));
    }

    pub fn is_pending(&self, level: u8) -> bool {
        self.pending & (1 << (level & 7)) != 0
    }

    /// Highest pending level, or 0.
    #[inline]
    pub fn level(&self) -> u8 {
        let p = self.pending & 0xfe;
        if p == 0 {
            0
        } else {
            7 - p.leading_zeros() as u8
        }
    }

    pub fn fdc_int(&mut self) {
        self.ioc_status |= 0x80;
        if self.ioc_status & 4 != 0 {
            self.ioc_source = IocSource::Fdc;
            self.raise(1);
        }
    }

    pub fn fdc_clear(&mut self) {
        self.ioc_status &= !0x80;
        if self.ioc_source == IocSource::Fdc {
            self.clear(1);
        }
    }

    pub fn fdd_int(&mut self) {
        if self.ioc_status & 2 != 0 {
            self.ioc_source = IocSource::Fdd;
            self.raise(1);
        }
    }

    pub fn hdd_int(&mut self) {
        self.ioc_status |= 0x10;
        if self.ioc_status & 8 != 0 {
            self.ioc_source = IocSource::Hdd;
            self.raise(1);
        }
    }

    pub fn ioc_ack(&mut self) -> u32 {
        match self.ioc_source {
            IocSource::Fdc => {
                // FDC INT is level-triggered on Sicilian IOCTRL: keep IPL 1
                // asserted until SENSEI or the result phase clears bit 7.
                if self.ioc_status & 0x84 == 0x84 {
                    self.raise(1);
                }
                self.ioc_vector as u32
            }
            IocSource::Fdd => self.ioc_vector as u32 + 1,
            IocSource::Hdd => self.ioc_vector as u32 + 2,
        }
    }

    pub fn ioc_read(&self, adr: u32) -> u8 {
        if adr == 0xe9c001 {
            self.ioc_status
        } else {
            0xff
        }
    }

    pub fn ioc_write(&mut self, adr: u32, data: u8) {
        match adr {
            0xe9c001 => {
                self.ioc_status = (self.ioc_status & 0xf0) | (data & 0x0f);
                if self.ioc_status & 0x84 == 0x84 {
                    self.ioc_source = IocSource::Fdc;
                    self.raise(1);
                } else if self.ioc_source == IocSource::Fdc {
                    self.clear(1);
                }
            }
            0xe9c003 => self.ioc_vector = data & 0xfc,
            _ => {}
        }
    }
}
