//! The draft SVD must parse with `svd-parser`, the parser svd2rust uses, and its
//! registers must not overlap. UNVERIFIED ON HARDWARE: this checks the file's shape,
//! not the register addresses or names.

use svd_parser::svd::RegisterCluster;

const SVD: &str = include_str!("../../../svd/fr245-main.svd");
const CPU_DOC: &str = include_str!("../../../docs/re/cpu-target.md");
const CHECKPOINTS: &str = include_str!("../../../docs/checkpoints.md");

#[test]
fn kinetis_k_series_bases_match_the_hypothesis() {
    // Bases as recalled from the Kinetis K-series map. Not checked against the
    // datasheet: this pins the draft to the hypothesis, not to the chip.
    let device = svd_parser::parse(SVD).expect("svd/fr245-main.svd parses");
    let expected = [
        ("MCG", 0x4006_4000),
        ("OSC", 0x4006_5000),
        ("SIM", 0x4004_7000),
        ("SIM_SCGC", 0x4004_8000),
        ("FTFE", 0x4002_0000),
        ("PMC", 0x4007_D000),
        ("SMC", 0x4007_E000),
        ("PIT", 0x4003_7000),
        ("EDMA", 0x4000_8000),
    ];
    for (name, base) in expected {
        let peripheral = device
            .peripherals
            .iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name} must be in the draft"));
        assert_eq!(peripheral.base_address, base, "{name} base");
    }
}

#[test]
fn sim_sdid_is_at_0x40048024() {
    // The identification read for checkpoint C-C3 targets this register.
    let device = svd_parser::parse(SVD).expect("svd/fr245-main.svd parses");
    let sim_scgc = device
        .peripherals
        .iter()
        .find(|p| p.name == "SIM_SCGC")
        .expect("SIM_SCGC is in the draft");
    let sdid = sim_scgc
        .registers
        .as_ref()
        .into_iter()
        .flatten()
        .find_map(|cluster| match cluster {
            RegisterCluster::Register(register) if register.name == "SDID" => Some(register),
            _ => None,
        })
        .expect("SDID is in SIM_SCGC");
    assert_eq!(
        sim_scgc.base_address + u64::from(sdid.address_offset),
        0x4004_8024
    );
}

#[test]
fn chip_identity_is_labelled_as_a_hypothesis() {
    // The chip is a Kinetis K-series hypothesis until C-C3 is read. Each file
    // must say so, and must name the confirming check.
    for (what, text) in [("svd", SVD), ("cpu-target.md", CPU_DOC)] {
        assert!(
            text.contains("K28F"),
            "{what} must name the K28F hypothesis"
        );
        assert!(text.contains("HYPOTHESIS"), "{what} must say HYPOTHESIS");
        assert!(text.contains("C-C3"), "{what} must cite checkpoint C-C3");
        assert!(
            text.contains("UNVERIFIED ON HARDWARE"),
            "{what} must be labelled"
        );
    }
    assert!(
        CHECKPOINTS.contains("| C-C3 |") && CHECKPOINTS.contains("0x40048024"),
        "docs/checkpoints.md must hold the C-C3 row with the SIM_SDID address"
    );
}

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
