use x68k_core::neptune::Neptune;

const BASE: u32 = 0xece200;
const fn reg(r: u32) -> u32 {
    BASE + r * 2
}
const DATA: u32 = BASE + 0x20;

fn start_nic(mac: [u8; 6], rcr: u8) -> Neptune {
    let mut n = Neptune::new();
    n.enabled = true;
    n.set_mac(mac);
    // Page 0, stop
    n.write(reg(0), 0x21);
    // DCR: word-wide DMA (WTS=1), normal
    n.write(reg(0x0e), 0x49);
    // RX ring: pages 0x46..0x80
    n.write(reg(0x01), 0x46); // PSTART
    n.write(reg(0x02), 0x80); // PSTOP
    n.write(reg(0x03), 0x46); // BNRY
    n.write(reg(0x07), 0xff); // clear ISR
    n.write(reg(0x0f), 0x03); // IMR: PRX | PTX
    n.write(reg(0x0c), rcr);  // RCR
    // Page 1: PAR0..5 and CURR
    n.write(reg(0), 0x61);
    for (i, &b) in mac.iter().enumerate() {
        n.write(reg(1 + i as u32), b);
    }
    n.write(reg(0x07), 0x47); // CURR
    // Page 0, start
    n.write(reg(0), 0x22);
    n
}

#[test]
fn prom_exposes_mac_and_ne2000_signature() {
    let mac = [0x02, 0x68, 0x00, 0x12, 0x34, 0x56];
    let mut n = Neptune::new();
    n.set_mac(mac);

    n.write(reg(0), 0x21); // page 0, stop
    n.write(reg(0x0e), 0x48); // DCR: byte-wide (WTS=0)
    n.write(reg(0x08), 0x00); // RSAR0
    n.write(reg(0x09), 0x00); // RSAR1
    n.write(reg(0x0a), 32);   // RBCR0
    n.write(reg(0x0b), 0);    // RBCR1
    n.write(reg(0), 0x0a);    // Remote Read + STA

    let prom: Vec<u8> = (0..32).map(|_| n.read(DATA)).collect();
    for (i, &b) in mac.iter().enumerate() {
        assert_eq!(prom[i * 2], b);
        assert_eq!(prom[i * 2 + 1], b);
    }
    assert_eq!(&prom[28..32], &[0x57, 0x57, 0x57, 0x57]);
}

#[test]
fn tx_and_rx_frames_raise_interrupts() {
    let mac = [0x02, 0x68, 0x00, 0xaa, 0xbb, 0xcc];
    let mut n = start_nic(mac, 0x04); // RCR_AB (accept broadcast)
    assert!(!n.irq_pending());

    // TX: write 60-byte frame to page 0x40 via Remote DMA Write, then CR_TXP.
    let mut tx = vec![0xff; 6]; // dst broadcast
    tx.extend_from_slice(&mac);
    tx.extend_from_slice(&[0x08, 0x06]); // ARP
    tx.resize(60, 0x42);

    n.write(reg(0x0e), 0x48); // byte-wide DMA
    n.write(reg(0x08), 0x00); // RSAR0
    n.write(reg(0x09), 0x40); // RSAR1 = 0x4000
    n.write(reg(0x0a), tx.len() as u8);
    n.write(reg(0x0b), 0);
    n.write(reg(0), 0x12); // Remote Write + STA
    for &b in &tx {
        n.write(DATA, b);
    }
    n.write(reg(0x04), 0x40); // TPSR
    n.write(reg(0x05), tx.len() as u8); // TBCR0
    n.write(reg(0x06), 0); // TBCR1
    n.write(reg(0), 0x26); // STA | TXP | RD2

    assert_eq!(n.pop_tx(), Some(tx));
    assert!(n.irq_pending());
    assert_ne!(n.read(reg(0x07)) & 0x02, 0, "ISR_PTX should be set");
    n.write(reg(0x07), 0xff);
    assert!(!n.irq_pending());

    // RX: push a broadcast frame and deliver into RX ring at page 0x47.
    let mut rx = vec![0xff; 6];
    rx.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef, 0x00, 0x01]);
    rx.extend_from_slice(&[0x08, 0x00]);
    rx.resize(60, 0x77);
    n.push_rx(rx.clone());
    n.deliver_rx();

    assert!(n.irq_pending());
    assert_ne!(n.read(reg(0x07)) & 0x01, 0, "ISR_PRX should be set");

    // Read 4-byte DP8390 header + frame from page 0x47 via Remote DMA Read.
    let total = 4 + rx.len();
    n.write(reg(0x08), 0x00);
    n.write(reg(0x09), 0x47);
    n.write(reg(0x0a), total as u8);
    n.write(reg(0x0b), 0);
    n.write(reg(0), 0x0a);
    let got: Vec<u8> = (0..total).map(|_| n.read(DATA)).collect();
    assert_ne!(got[0] & 0x01, 0, "RSR_PRX");
    assert_eq!(got[1], 0x48, "next page");
    assert_eq!(u16::from_le_bytes([got[2], got[3]]) as usize, total + 4, "header + frame + 4B FCS");
    assert_eq!(&got[4..], rx.as_slice());
}

#[test]
fn rx_filter_respects_unicast_and_promiscuous_modes() {
    let mac = [0x02, 0x68, 0x00, 0x01, 0x02, 0x03];
    let mut n = start_nic(mac, 0x00); // unicast only

    let mut foreign = vec![0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
    foreign.resize(60, 0);
    n.push_rx(foreign.clone());
    n.deliver_rx();
    assert!(!n.irq_pending(), "foreign unicast should be dropped");

    // Enable promiscuous mode (RCR_PRO = 0x10).
    n.write(reg(0x0c), 0x10);
    n.push_rx(foreign);
    n.deliver_rx();
    assert!(n.irq_pending(), "promiscuous mode accepts foreign unicast");
}
