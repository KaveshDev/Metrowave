use std::fs;
use std::path::PathBuf;

use metrolist_settings::{AppPaths, Localizer, SettingsStore, StringCatalog, ThemeMode};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "metrolist_settings_integ_{name}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn ref_compose_resources() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("metrolist-ref")
        .join("shared")
        .join("src")
        .join("commonMain")
        .join("composeResources")
}

#[test]
fn dpapi_secrets_and_blobs_stay_outside_properties() {
    let dir = temp_dir("dpapi_blobs");
    let paths = AppPaths::from_isolated_root(dir.clone());
    let store = SettingsStore::open(paths.clone()).unwrap();

    store.set_theme_mode(ThemeMode::PURE_BLACK);
    store.set_string("innerTubeCookie", "SAPISID=secret_value_123");
    store.set_string("lastHomePageJson", "{\"sections\":[1,2,3]}");
    store.flush().unwrap();

    let props_raw = fs::read_to_string(paths.settings_file()).unwrap();
    assert!(!props_raw.contains("SAPISID"));
    assert!(!props_raw.contains("secret_value_123"));
    assert!(!props_raw.contains("lastHomePageJson"));

    let reloaded = SettingsStore::open(paths.clone()).unwrap();
    assert_eq!(reloaded.theme_mode(), ThemeMode::PURE_BLACK);
    assert_eq!(reloaded.inner_tube_cookie(), "SAPISID=secret_value_123");
    assert_eq!(
        reloaded.get_string("lastHomePageJson", ""),
        "{\"sections\":[1,2,3]}"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn recovers_from_corrupt_properties_using_pending_file() {
    let dir = temp_dir("pending");
    let paths = AppPaths::from_isolated_root(dir.clone());
    fs::create_dir_all(&paths.config_dir).unwrap();
    // Write a corrupt settings.properties and valid .pending fallback.
    fs::write(paths.settings_file(), b"\xff\xfe\x00broken").unwrap();
    fs::write(
        metrolist_settings::properties::pending_path(&paths.settings_file()),
        "contentLanguage=fr\nthemeMode=2\n",
    )
    .unwrap();

    let store = SettingsStore::open(paths.clone()).unwrap();
    assert_eq!(store.content_language(), "fr");
    assert_eq!(store.theme_mode(), ThemeMode::AUTO);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn loads_english_and_localized_strings_from_compose_resources() {
    let res = ref_compose_resources();
    if !res.join("values/strings.xml").is_file() {
        return;
    }

    let loc = Localizer::load_from_resources_dir(&res, "es-ES");
    assert_eq!(loc.str("app_name"), "Metrolist");
    assert!(loc.bundled_language_tags().len() >= 10);
    let default_cat =
        StringCatalog::parse_xml(&fs::read_to_string(res.join("values/strings.xml")).unwrap())
            .unwrap();
    assert_eq!(default_cat.get("app_name"), Some("Metrolist"));
}
