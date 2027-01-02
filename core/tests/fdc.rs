use x68k_core::fdc::{blank_disk, Fdc, INSERT_DELAY};
use x68k_core::irq::Irq;

fn fdc_with_ready_disk(drive: usize) -> (Fdc, Irq) {
    let mut fdc = Fdc::default();
    let mut irq = Irq::default();
    assert!(fdc.fdd.insert(drive, &blank_disk(), false, &mut irq));
    for _ in 0..INSERT_DELAY {
        fdc.fdd.tick(&mut irq);
    }
    assert!(fdc.fdd.is_ready(drive as i32));
    (fdc, irq)
}

fn read_result(fdc: &mut Fdc, irq: &mut Irq) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let msr = fdc.read(0xe94001, irq);
        assert_ne!(msr & 0x80, 0, "RQM should be set");
        if msr & 0x40 == 0 {
            break;
        }
        assert_ne!(msr & 0x10, 0, "CB should be set while DIO is set");
        out.push(fdc.read(0xe94003, irq));
    }
    out
}

#[test]
fn sense_interrupt_status_returns_one_byte_when_idle_and_two_after_recalibrate() {
    let mut fdc = Fdc::default();
    let mut irq = Irq::default();

    // Idle SENSEI returns 1 byte: ST0 = 0x80 (invalid command / no pending int).
    fdc.write(0xe94003, 0x08, &mut irq);
    assert_eq!(read_result(&mut fdc, &mut irq), vec![0x80]);

    // NetBSD fdprobe sequence: force_ready + select drive + RECALIBRATE -> 2 bytes.
    fdc.force_ready = true;
    for (drive, expected_st0) in [(0u8, 0x20u8), (1, 0x21), (2, 0x52)] {
        fdc.write(0xe94007, 0x80 | drive, &mut irq);
        fdc.write(0xe94003, 0x07, &mut irq);
        fdc.write(0xe94003, drive, &mut irq);
        assert_ne!(irq.ioc_read(0xe9c001) & 0x80, 0);

        fdc.write(0xe94003, 0x08, &mut irq);
        let res = read_result(&mut fdc, &mut irq);
        assert_eq!(res, vec![expected_st0, 0]);
        assert_eq!(irq.ioc_read(0xe9c001) & 0x80, 0, "SENSEI clears FDC INT");
    }
}

#[test]
fn motor_on_raises_ready_changed_interrupt_once() {
    let (mut fdc, mut irq) = fdc_with_ready_disk(1);
    irq.ioc_write(0xe9c001, 0x04); // enable FDC IRQ

    // Turning motor ON for drive 1 raises ST0 = 0xc1 (ready changed).
    fdc.write(0xe94007, 0x81, &mut irq);
    assert!(irq.is_pending(1));
    assert_ne!(irq.ioc_read(0xe9c001) & 0x80, 0);
    fdc.write(0xe94003, 0x08, &mut irq);
    assert_eq!(read_result(&mut fdc, &mut irq), vec![0xc1, 0]);
    assert!(!irq.is_pending(1));

    // Re-writing motor ON for the same drive does not spuriously re-trigger.
    fdc.write(0xe94007, 0x81, &mut irq);
    assert!(!irq.is_pending(1));
}

#[test]
fn sicilian_fdc_irq_is_level_triggered_until_sensei() {
    let (mut fdc, mut irq) = fdc_with_ready_disk(0);
    irq.ioc_write(0xe9c003, 0x60);
    irq.ioc_write(0xe9c001, 0x04);

    // Trigger SEEK on drive 0 -> cylinder 3.
    fdc.write(0xe94007, 0x80, &mut irq);
    fdc.write(0xe94003, 0x08, &mut irq);
    let _ = read_result(&mut fdc, &mut irq);

    fdc.write(0xe94003, 0x0f, &mut irq);
    fdc.write(0xe94003, 0x00, &mut irq);
    fdc.write(0xe94003, 0x03, &mut irq);
    assert!(irq.is_pending(1));

    // First ACK without SENSEI (NetBSD SEEKWAIT): IPL 1 stays asserted.
    irq.clear(1);
    assert_eq!(irq.ioc_ack(), 0x60);
    assert!(irq.is_pending(1), "level-triggered FDC IRQ must remain pending");

    // Second handler calls SENSEI (NetBSD SEEKCOMPLETE): clears IPL 1.
    fdc.write(0xe94003, 0x08, &mut irq);
    assert_eq!(read_result(&mut fdc, &mut irq), vec![0x20, 3]);
    assert!(!irq.is_pending(1));
}

#[test]
fn dmac_terminal_count_ends_multi_sector_read() {
    let (mut fdc, mut irq) = fdc_with_ready_disk(1);
    irq.ioc_write(0xe9c001, 0x04);

    fdc.write(0xe94007, 0x81, &mut irq);
    fdc.write(0xe94003, 0x08, &mut irq);
    let _ = read_result(&mut fdc, &mut irq);

    // Issue READ DATA for R=1 with EOT=8 (NetBSD reads 1 sector via DMAC MTC=1024).
    for b in [0x46u8, 0x01, 0x00, 0x00, 0x01, 0x03, 0x08, 0x35, 0xff] {
        fdc.write(0xe94003, b, &mut irq);
    }
    assert!(fdc.data_ready());
    let mut sector = Vec::with_capacity(1024);
    for _ in 0..1024 {
        sector.push(fdc.read(0xe94003, &mut irq));
    }
    assert_eq!(sector[0], 0x60, "blank 2HD boot sector starts with 0x60");

    // FDC advanced to sector 2 because R(1) < EOT(8); DMAC TC ends the command.
    assert!(fdc.data_ready());
    fdc.tc(&mut irq);
    assert!(!fdc.data_ready());
    assert!(irq.is_pending(1));

    let res = read_result(&mut fdc, &mut irq);
    assert_eq!(res.len(), 7);
    assert_eq!(res[0] & 0xc0, 0, "normal termination ST0={:#x}", res[0]);
    assert!(!irq.is_pending(1));
}
