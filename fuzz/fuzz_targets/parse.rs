#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Parsing must never panic. Input that parses must serialize back to
    // exactly the same bytes, and the output must parse to the same value.
    if let Ok(gcd) = gcd::parse(data) {
        let bytes = gcd.to_bytes();
        assert_eq!(bytes, data, "to_bytes(parse(x)) must equal x");
        let again = gcd::parse(&bytes).expect("to_bytes output must parse");
        assert_eq!(again, gcd);
    }
});
