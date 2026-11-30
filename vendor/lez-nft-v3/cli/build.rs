// Sets `cfg(lez_signs_zone)` and `LEZ_BUILD_VERSION` from the LEZ version table
// (../lez-versions.json `build`; scripts/lez-version.mjs keeps the Cargo tags equal to it).
fn main() {
    let table = "../lez-versions.json";
    println!("cargo::rerun-if-changed={table}");
    println!("cargo::rustc-check-cfg=cfg(lez_signs_zone)");
    let text = std::fs::read_to_string(table).expect("the LEZ version table");
    let json: serde_json::Value = serde_json::from_str(&text).expect("the LEZ version table is JSON");
    let build = json["build"].as_str().expect("the table names its build version");
    let entry = &json["versions"][build];
    assert!(entry.is_object(), "the table has no entry for its build version {build}");
    println!("cargo::rustc-env=LEZ_BUILD_VERSION={build}");
    if entry["signs_zone"] == true {
        println!("cargo::rustc-cfg=lez_signs_zone");
    }
}
