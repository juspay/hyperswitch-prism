use super::tamara_locale;

#[test]
fn passes_through_supported_locales() {
    assert_eq!(tamara_locale(Some("ar_SA")).as_deref(), Some("ar_SA"));
    assert_eq!(tamara_locale(Some("en_US")).as_deref(), Some("en_US"));
}

#[test]
fn normalizes_case_and_separator() {
    assert_eq!(tamara_locale(Some("AR-sa")).as_deref(), Some("ar_SA"));
    assert_eq!(tamara_locale(Some("en-us")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("EN_us")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("  en_US  ")).as_deref(), Some("en_US"));
}

#[test]
fn expands_bare_language_codes() {
    assert_eq!(tamara_locale(Some("ar")).as_deref(), Some("ar_SA"));
    assert_eq!(tamara_locale(Some("en")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("AR")).as_deref(), Some("ar_SA"));
}

#[test]
fn expands_full_language_names() {
    assert_eq!(tamara_locale(Some("ENGLISH")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("english")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("English")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("ARABIC")).as_deref(), Some("ar_SA"));
    assert_eq!(tamara_locale(Some("arabic")).as_deref(), Some("ar_SA"));
}

#[test]
fn collapses_regions_outside_enum_to_language_default() {
    assert_eq!(tamara_locale(Some("en_GB")).as_deref(), Some("en_US"));
    assert_eq!(tamara_locale(Some("ar_AE")).as_deref(), Some("ar_SA"));
    assert_eq!(tamara_locale(Some("ar-SA-x-private")).as_deref(), Some("ar_SA"));
}

#[test]
fn drops_unsupported_or_blank_locales() {
    assert_eq!(tamara_locale(None), None);
    assert_eq!(tamara_locale(Some("")), None);
    assert_eq!(tamara_locale(Some("   ")), None);
    assert_eq!(tamara_locale(Some("fr")), None);
    assert_eq!(tamara_locale(Some("hi_IN")), None);
    assert_eq!(tamara_locale(Some("_")), None);
}
