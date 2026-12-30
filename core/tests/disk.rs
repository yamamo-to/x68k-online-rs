//! DIM and D88 disk image tests, driven through the floppy controller registers.

use x68k_core::fdc::{Fdc, XDF_SIZE, is_supported};
use x68k_core::irq::Irq;

struct Rig {
    fdc: Fdc,
    irq: Irq,
}

impl Rig {
    fn new(image: &[u8]) -> Self {
        let mut r = Rig {
            fdc: Fdc::default(),
            irq: Irq::default(),
        };
        assert!(r.fdc.fdd.insert(1, image, false, &mut r.irq));
        for _ in 0..3 {
            r.fdc.fdd.tick(&mut r.irq);
        }
        r.fdc.write(0xe94007, 0x81, &mut r.irq);
        r
    }

    fn cmd(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.fdc.write(0xe94003, b, &mut self.irq);
        }
    }

    fn out(&mut self, n: usize) -> Vec<u8> {
        (0..n)
            .map(|_| self.fdc.read(0xe94003, &mut self.irq))
            .collect()
    }

    fn seek(&mut self, c: u8) {
        self.cmd(&[0x0f, 1, c]);
        self.cmd(&[0x08]);
        self.out(2);
    }

    fn read(&mut self, [c, h, r, n]: [u8; 4]) -> Option<Vec<u8>> {
        self.seek(c);
        self.cmd(&[0x46, (h & 1) << 2 | 1, c, h, r, n, r, 0x35, 0xff]);
        if !self.fdc.data_ready() {
            assert_ne!(self.out(7)[0] & 0x40, 0);
            return None;
        }
        let data = self.out(128 << n);
        assert_eq!(self.out(7)[0] & 0xc0, 0);
        Some(data)
    }
}

/// Builds a DIM image whose sectors are filled with their track number + 1.
fn dim(kind: u8, track: usize, tracks: &[usize]) -> Vec<u8> {
    let mut d = vec![0u8; 256];
    d[0] = kind;
    d[0xab..0xb6].copy_from_slice(b"DIFC HEADER");
    for &t in tracks {
        d[1 + t] = 1;
        d.extend(std::iter::repeat_n(t as u8 + 1, track));
    }
    d
}

#[test]
fn detects_supported_images() {
    assert!(is_supported(&vec![0; XDF_SIZE]));
    assert!(is_supported(&dim(0, 8192, &[0, 1])));
    let mut d = dim(0, 8192, &[0, 1]);
    d[0xab] = 0;
    assert!(is_supported(&d));
    assert!(!is_supported(&[0x50; 4096]));
    let d = dim(0, 8192, &[0, 1]);
    assert!(!is_supported(&d[..d.len() - 1]));
}

#[test]
fn dim_skips_absent_tracks() {
    let mut r = Rig::new(&dim(0, 8192, &[0, 3]));
    assert_eq!(r.read([0, 0, 1, 3]).unwrap(), vec![1; 1024]);
    assert_eq!(r.read([1, 1, 8, 3]).unwrap(), vec![4; 1024]);
    assert!(r.read([0, 1, 1, 3]).is_none());
    r.seek(0);
    r.cmd(&[0x4a, 5]);
    assert_ne!(r.out(7)[0] & 0x40, 0);
}

#[test]
fn dim_layouts() {
    let mut r = Rig::new(&dim(1, 9216, &[0, 1]));
    assert_eq!(r.read([0, 0, 1, 3]).unwrap()[0], 1);
    assert_eq!(r.read([0, 1, 18, 3]).unwrap()[0], 2);
    let mut r = Rig::new(&dim(3, 9216, &[0, 1]));
    assert_eq!(r.read([0, 0x81, 9, 3]).unwrap()[0], 2);
    let mut r = Rig::new(&dim(2, 7680, &[0, 1]));
    assert_eq!(r.read([0, 1, 15, 2]).unwrap(), vec![2; 512]);
    let mut r = Rig::new(&dim(9, 9216, &[0, 1]));
    assert_eq!(r.read([0, 1, 18, 2]).unwrap(), vec![2; 512]);
    assert!(r.read([0, 1, 19, 2]).is_none());
}

#[test]
fn writes_are_exported_in_the_original_format() {
    for (image, at) in [
        (vec![0; XDF_SIZE], 8192 + 1024),
        (dim(0, 8192, &[1, 5]), 256 + 1024),
    ] {
        let mut r = Rig::new(&image);
        let disk = |r: &Rig| {
            let d = r.fdc.fdd.drives[1].as_ref().unwrap();
            (d.dirty, d.export())
        };
        assert_eq!(disk(&r), (false, image.clone()));
        r.seek(0);
        r.cmd(&[0x45, 5, 0, 1, 2, 3, 2, 0x35, 0xff]);
        r.cmd(&[0x5a; 1024]);
        assert_eq!(r.out(7)[0] & 0xc0, 0);
        let mut want = image.clone();
        want[at..at + 1024].fill(0x5a);
        assert_eq!(disk(&r), (true, want.clone()));

        // An eject requested by software keeps the contents for the host.
        r.fdc.write(0xe94005, 0x22, &mut r.irq);
        r.fdc.write(0xe94005, 0x20, &mut r.irq);
        assert!(r.fdc.fdd.drives[1].is_none());
        assert_eq!(r.fdc.fdd.ejected[1].take().unwrap().export(), want);
    }
}

/// One D88 sector: (id, deleted, status, fill).
type Sector = ([u8; 4], bool, u8, u8);

fn d88(tracks: &[(usize, &[Sector])]) -> Vec<u8> {
    let mut d = vec![0u8; 0x2b0];
    d[..4].copy_from_slice(b"TEST");
    d[0x1b] = 0x20;
    for &(t, sectors) in tracks {
        let at = d.len() as u32;
        d[0x20 + t * 4..0x24 + t * 4].copy_from_slice(&at.to_le_bytes());
        for &(id, deleted, status, fill) in sectors {
            let len = 128u16 << id[3];
            d.extend(id);
            d.extend((sectors.len() as u16).to_le_bytes());
            d.extend([0, if deleted { 0x10 } else { 0 }, status, 0, 0, 0, 0, 0]);
            d.extend(len.to_le_bytes());
            d.extend(std::iter::repeat_n(fill, len as usize));
        }
    }
    let len = d.len() as u32;
    d[0x1c..0x20].copy_from_slice(&len.to_le_bytes());
    d
}

impl Rig {
    /// Runs a transfer command and returns its data and status bytes.
    fn xfer(&mut self, cmd: u8, h: u8, [c, ih, r, n]: [u8; 4]) -> (Vec<u8>, [u8; 3]) {
        self.cmd(&[cmd, h << 2 | 1, c, ih, r, n, r, 0x35, 0xff]);
        let mut data = Vec::new();
        while self.fdc.data_ready() {
            data.extend(self.out(1));
        }
        let s = self.out(7);
        (data, [s[0] & 0xc0, s[1], s[2]])
    }

    fn export(&self) -> Vec<u8> {
        self.fdc.fdd.drives[1].as_ref().unwrap().export()
    }
}

#[test]
fn d88_keeps_per_sector_ids_and_flags() {
    let image = d88(&[
        (
            0,
            &[
                ([0, 0, 5, 3], false, 0, 0x11),
                ([0, 0, 2, 1], false, 0, 0x22),
                ([0, 0, 9, 2], true, 0, 0x33),
                ([0, 0, 7, 2], false, 0xb0, 0x44),
                ([0, 0, 8, 2], false, 0xa0, 0x55),
                ([0, 0, 6, 2], false, 0xf0, 0x66),
            ],
        ),
        (3, &[([0x40, 1, 0xf5, 1], false, 0, 0x77)]),
    ]);
    assert!(is_supported(&image));
    assert!(!is_supported(&image[..image.len() - 1]));
    let mut r = Rig::new(&image);
    assert_eq!(r.export(), image);

    r.cmd(&[0x4a, 1]);
    assert_eq!(r.out(7)[3..], [0, 0, 5, 3]);
    r.cmd(&[0x4a, 1]);
    assert_eq!(r.out(7)[3..], [0, 0, 2, 1]);

    assert_eq!(r.xfer(0x46, 0, [0, 0, 2, 1]), (vec![0x22; 256], [0, 0, 0]));
    assert_eq!(r.xfer(0x46, 0, [0, 0, 2, 2]).1, [0x40, 0x04, 0]);
    assert_eq!(
        r.xfer(0x46, 0, [0, 0, 9, 2]),
        (vec![0x33; 512], [0, 0, 0x40])
    );
    assert_eq!(r.xfer(0x4c, 0, [0, 0, 9, 2]).1, [0, 0, 0]);
    assert_eq!(r.xfer(0x46, 0, [0, 0, 7, 2]).1, [0x40, 0x20, 0x20]);
    assert_eq!(r.xfer(0x46, 0, [0, 0, 8, 2]).1, [0x40, 0x20, 0]);
    assert_eq!(r.xfer(0x46, 0, [0, 0, 6, 2]).1, [0x40, 0, 0x01]);
    // Diagnostic reads deliver the data even with a CRC error.
    assert_eq!(r.xfer(0x42, 0, [0, 0, 5, 3]).1, [0, 0, 0]);
    r.xfer(0x46, 0, [0, 0, 9, 2]);
    assert_eq!(
        r.xfer(0x42, 0, [0, 0, 7, 2]),
        (vec![0x44; 512], [0, 0x20, 0x20])
    );
    assert_eq!(r.xfer(0x46, 1, [0, 1, 1, 3]).1, [0x40, 0x04, 0]);

    r.seek(1);
    assert_eq!(r.xfer(0x46, 1, [0x40, 1, 0xf5, 1]).0, vec![0x77; 256]);
}

#[test]
fn d88_writes_and_formats() {
    let image = d88(&[
        (0, &[([0, 0, 1, 3], false, 0, 1)]),
        (2, &[([1, 0, 1, 3], false, 0, 2)]),
    ]);
    let mut r = Rig::new(&image);
    r.cmd(&[0x49, 1, 0, 0, 1, 3, 1, 0x35, 0xff]);
    r.cmd(&[0x5a; 1024]);
    assert_eq!(r.out(7)[0] & 0xc0, 0);
    assert_eq!(
        r.xfer(0x46, 0, [0, 0, 1, 3]),
        (vec![0x5a; 1024], [0, 0, 0x40])
    );

    // Writing to an unformatted track fails before any data is taken.
    r.cmd(&[0x45, 5, 0, 1, 1, 3, 1, 0x35, 0xff]);
    assert!(!r.fdc.data_ready());
    assert_eq!(r.out(7)[1], 0x04);

    r.cmd(&[0x4d, 5, 2, 2, 0x54, 0xe5]);
    r.cmd(&[0, 1, 1, 2, 0, 1, 2, 2]);
    assert_eq!(r.out(7)[0] & 0xc0, 0);

    let out = r.export();
    assert!(is_supported(&out));
    for mut r in [r, Rig::new(&out)] {
        r.seek(0);
        assert_eq!(r.xfer(0x46, 1, [0, 1, 2, 2]).0, vec![0xe5; 512]);
        assert_eq!(r.xfer(0x4c, 0, [0, 0, 1, 3]).0, vec![0x5a; 1024]);
        assert_eq!(r.read([1, 0, 1, 3]).unwrap(), vec![2; 1024]);
    }

    let mut locked = image;
    locked[0x1a] = 0x10;
    let mut r = Rig::new(&locked);
    r.cmd(&[0x45, 1, 0, 0, 1, 3, 1, 0x35, 0xff]);
    assert_eq!(r.out(7)[1], 0x02);
}

#[test]
fn blank_disk_has_a_fat12_layout() {
    let d = x68k_core::fdc::blank_disk();
    assert!(is_supported(&d));
    let le = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]) as usize;
    assert_eq!(le(0x13) * 1024, XDF_SIZE);
    assert_eq!((d[0x10], le(0x11), le(0x16)), (2, 192, 2));
    for fat in [0x400, 0xc00] {
        assert_eq!(d[fat..fat + 4], [0xfe, 0xff, 0xff, 0]);
    }
}
