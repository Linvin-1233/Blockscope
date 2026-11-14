use blockscope_item::{SpecialItemHandlers, scan_coverage};
use blockscope_material::AssetSource;
use std::path::Path;

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn scans_a_real_client_jar() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let data_version = std::env::var("MINECRAFT_DATA_VERSION")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4903);
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();

    let report = scan_coverage(source, data_version, SpecialItemHandlers::default()).unwrap();
    assert!(report.total > 1000);
    assert_eq!(report.missing, 0);
    assert_eq!(report.unsupported_definitions, 0);
    assert_eq!(report.unsupported_properties, 0);
}
