use std::collections::BTreeSet;

use zapii::i18n::{extract_placeholders, I18n, Locale};

#[test]
fn en_and_pl_catalogs_match_keys_and_placeholders() {
    let i18n = I18n::new(Locale::En, None);
    let en = i18n.catalog(Locale::En);
    let pl = i18n.catalog(Locale::Pl);

    let en_keys: BTreeSet<_> = en.keys().cloned().collect();
    let pl_keys: BTreeSet<_> = pl.keys().cloned().collect();

    assert_eq!(en_keys, pl_keys, "Locale key sets must be identical");
    assert!(en_keys.len() >= 80);

    for k in &en_keys {
        assert!(!en[k].trim().is_empty(), "Empty EN value for {k}");
        assert!(!pl[k].trim().is_empty(), "Empty PL value for {k}");
        assert_eq!(
            extract_placeholders(&en[k]),
            extract_placeholders(&pl[k]),
            "Placeholder mismatch on key {k}"
        );
    }
}

#[test]
fn locale_parsing_and_runtime_switch() {
    assert_eq!(Locale::parse("pl_PL.UTF-8"), Some(Locale::Pl));
    assert_eq!(Locale::parse("en_US.UTF-8"), Some(Locale::En));
    assert_eq!(Locale::from_str_or_env("en", Some("pl")), Locale::Pl);
    assert_eq!(Locale::from_str_or_env("pl", None), Locale::Pl);

    let mut i18n = I18n::new(Locale::En, None);
    assert_eq!(i18n.weekday_short(1), "Mon");
    assert_eq!(i18n.accept_language_header(), "en-US,en;q=0.9,pl;q=0.5");

    i18n.set_locale(Locale::Pl);
    assert_eq!(i18n.weekday_short(1), "Pn");
    assert_eq!(i18n.weekday_full(3), "Środa");
    assert_eq!(i18n.accept_language_header(), "pl-PL,pl;q=0.9,en;q=0.8");
}

#[test]
fn user_locale_overrides_from_config_dir() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pl.toml"),
        "[tabs]\ntimetable = \"Mój Plan\"\n",
    )
    .unwrap();

    let i18n = I18n::new(Locale::Pl, Some(dir.path().to_path_buf()));
    assert_eq!(i18n.t("tabs.timetable"), "Mój Plan");
    assert_eq!(i18n.t("tabs.courses"), "Przedmioty");
}
