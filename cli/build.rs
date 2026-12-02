// Sets `cfg(lez_signs_zone)` when the LEZ version this crate is built against (the version
// table's `build`, ../networks/lez-versions.json; its Cargo tag is kept equal to it by
// scripts/networks.mjs) signs the zone (v0.4.1 on). Code that differs between versions
// (WitnessSet::sign, message_with_keys, the wallet's zone) switches on it.
fn main() {
    let table = "../networks/lez-versions.json";
    println!("cargo::rerun-if-changed={table}");
    println!("cargo::rustc-check-cfg=cfg(lez_signs_zone)");
    let text = std::fs::read_to_string(table).expect("the LEZ version table");
    let json: serde_json::Value = serde_json::from_str(&text).expect("the LEZ version table is JSON");
    let build = json["build"].as_str().expect("the table names its build version");
    let entry = &json["versions"][build];
    assert!(entry.is_object(), "the table has no entry for its build version {build}");
    // The version line says which LEZ this CLI speaks (`names --version`: "0.19.0 (LEZ v0.4.1)").
    println!("cargo::rustc-env=NAMES_LEZ_TAG={}", entry["tag"].as_str().expect("the build version's tag"));
    if entry["signs_zone"] == true {
        println!("cargo::rustc-cfg=lez_signs_zone");
    }
}
