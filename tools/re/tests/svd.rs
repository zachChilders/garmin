//! The draft SVD must parse with `svd-parser`, the parser svd2rust uses, and its
//! registers must not overlap. UNVERIFIED ON HARDWARE: this checks the file's shape,
//! not the register addresses or names.

use svd_parser::svd::RegisterCluster;

const SVD: &str = include_str!("../../../svd/fr245-main.svd");

#[test]
fn draft_svd_parses() {
    let device = svd_parser::parse(SVD).expect("svd/fr245-main.svd parses");
    assert_eq!(device.name, "FR245_MAIN");
    assert!(device.cpu.is_some(), "the cpu element must parse");
    assert!(
        device.peripherals.iter().any(|p| p.name == "FTFE"),
        "FTFE must be present"
    );
    assert!(
        device.peripherals.len() >= 15,
        "expected the P2-3 candidates plus SCB, NVIC and SysTick, got {}",
        device.peripherals.len()
    );
}

#[test]
fn draft_svd_registers_do_not_overlap() {
    let device = svd_parser::parse(SVD).expect("svd/fr245-main.svd parses");
    for peripheral in &device.peripherals {
        let Some(clusters) = peripheral.registers.as_ref() else {
            continue;
        };
        let mut spans: Vec<(u32, u32, &str)> = Vec::new();
        for cluster in clusters {
            if let RegisterCluster::Register(register) = cluster {
                let bytes = register.properties.size.unwrap_or(32) / 8;
                let start = register.address_offset;
                spans.push((start, start + bytes, register.name.as_str()));
            }
        }
        spans.sort_unstable();
        for pair in spans.windows(2) {
            let (_, end_a, name_a) = pair[0];
            let (start_b, _, name_b) = pair[1];
            assert!(
                end_a <= start_b,
                "{}: {name_a} overlaps {name_b}",
                peripheral.name
            );
        }
    }
}
