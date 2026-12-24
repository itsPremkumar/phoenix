use std::collections::BTreeMap;

pub const DEFAULT_LOCALE: &str = "en";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Locale {
    tag: String,
    language: String,
}

impl Locale {
    #[must_use]
    pub fn parse(tag: &str) -> Option<Self> {
        let tag = tag.trim().replace('_', "-");
        let mut parts = tag.split('-');
        let language = parts.next()?.to_ascii_lowercase();
        if language.is_empty()
            || language.len() > 8
            || !language.chars().all(|c| c.is_ascii_alphabetic())
        {
            return None;
        }
        Some(Self { tag, language })
    }

    #[must_use]
    pub fn tag(&self) -> &str {
        &self.tag
    }

    #[must_use]
    pub fn language(&self) -> &str {
        &self.language
    }
}

impl std::fmt::Display for Locale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.tag)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    locale: Locale,
    messages: BTreeMap<String, String>,
}

impl Catalog {
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            messages: BTreeMap::new(),
        }
    }

    /// Parses a catalog from a JSON string map.
    ///
    /// # Errors
    ///
    /// Returns an error when `json` is not a JSON object whose values are all
    /// strings.
    pub fn from_json(locale: Locale, json: &str) -> Result<Self, String> {
        let parsed: BTreeMap<String, String> = serde_json::from_str(json)
            .map_err(|error| format!("the {locale} catalog is not a JSON string map: {error}"))?;
        Ok(Self {
            locale,
            messages: parsed,
        })
    }

    #[must_use]
    pub fn locale(&self) -> &Locale {
        &self.locale
    }

    pub fn insert(&mut self, key: impl Into<String>, template: impl Into<String>) {
        self.messages.insert(key.into(), template.into());
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(String::as_str)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    #[must_use]
    pub fn builtin(locale: Locale) -> Option<Self> {
        let strings: &[(&str, &str)] = match locale.language() {
            "en" => ENGLISH,
            "es" => SPANISH,
            "fr" => FRENCH,
            "de" => GERMAN,
            "hi" => HINDI,
            "zh" => CHINESE,
            "ja" => JAPANESE,
            _ => return None,
        };
        Some(Self::from_pairs(locale, strings))
    }

    fn from_pairs(locale: Locale, strings: &[(&str, &str)]) -> Self {
        let mut catalog = Self::new(locale);
        for (key, value) in strings {
            catalog.insert(*key, *value);
        }
        catalog
    }
}

#[derive(Debug, Clone)]
pub struct Translator {
    active: Catalog,
    fallback: Catalog,
}

impl Default for Translator {
    fn default() -> Self {
        Self::english()
    }
}

impl Translator {
    #[must_use]
    pub fn english() -> Self {
        // `DEFAULT_LOCALE` is the constant `en`, so the default locale is
        // built directly instead of parsing (and the English catalog exists).
        let locale = Locale {
            tag: DEFAULT_LOCALE.to_owned(),
            language: DEFAULT_LOCALE.to_owned(),
        };
        let fallback = Catalog::from_pairs(locale, ENGLISH);
        Self {
            active: fallback.clone(),
            fallback,
        }
    }

    #[must_use]
    pub fn for_locale(locale: &Locale) -> Self {
        let mut translator = Self::english();
        if let Some(catalog) = Catalog::builtin(locale.clone()) {
            translator.active = catalog;
        }
        translator
    }

    #[must_use]
    pub fn with_catalog(mut self, catalog: Catalog) -> Self {
        self.active = catalog;
        self
    }

    #[must_use]
    pub fn locale(&self) -> &Locale {
        self.active.locale()
    }

    #[must_use]
    pub fn translate(&self, key: &str) -> String {
        self.active
            .get(key)
            .or_else(|| self.fallback.get(key))
            .unwrap_or(key)
            .to_string()
    }

    #[must_use]
    pub fn format(&self, key: &str, values: &[(&str, &str)]) -> String {
        let template = self.translate(key);
        interpolate(&template, values)
    }
}

#[must_use]
pub fn interpolate(template: &str, values: &[(&str, &str)]) -> String {
    let mut rendered = template.to_string();
    for (name, value) in values {
        rendered = rendered.replace(&format!("{{{name}}}"), value);
    }
    rendered
}

#[must_use]
pub fn detect_locale() -> Option<Locale> {
    for variable in ["PHOENIX_LANG", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(variable) {
            let value = value.split('.').next().unwrap_or("");
            if let Some(locale) = Locale::parse(value) {
                return Some(locale);
            }
        }
    }
    None
}

#[must_use]
pub fn translator_from_env() -> Translator {
    detect_locale()
        .map(|locale| Translator::for_locale(&locale))
        .unwrap_or_default()
}

const ENGLISH: &[(&str, &str)] = &[
    ("cli.ready", "Ready."),
    ("cli.cancelled", "Cancelled."),
    ("cli.approval_required", "Approval required for {tool}."),
    ("cli.approval_granted", "Approved {tool}."),
    ("cli.approval_denied", "Denied {tool}."),
    ("cli.run_failed", "Run {run} failed: {reason}"),
    ("cli.no_model", "No model is configured."),
    ("cli.goodbye", "Goodbye."),
    ("tool.completed", "{tool} completed in {ms} ms."),
    ("tool.failed", "{tool} failed: {reason}"),
    ("session.saved", "Session saved."),
    ("session.none", "No session is selected."),
    ("error.invalid_argument", "Invalid argument: {argument}"),
    ("error.permission_denied", "Permission denied: {reason}"),
];

const SPANISH: &[(&str, &str)] = &[
    ("cli.ready", "Listo."),
    ("cli.cancelled", "Cancelado."),
    (
        "cli.approval_required",
        "Se requiere aprobación para {tool}.",
    ),
    ("cli.approval_granted", "Se aprobó {tool}."),
    ("cli.approval_denied", "Se denegó {tool}."),
    ("cli.run_failed", "La ejecución {run} falló: {reason}"),
    ("cli.no_model", "No hay ningún modelo configurado."),
    ("cli.goodbye", "Hasta luego."),
    ("tool.completed", "{tool} terminó en {ms} ms."),
    ("tool.failed", "{tool} falló: {reason}"),
    ("session.saved", "Sesión guardada."),
    ("session.none", "No hay ninguna sesión seleccionada."),
    ("error.invalid_argument", "Argumento no válido: {argument}"),
    ("error.permission_denied", "Permiso denegado: {reason}"),
];

const FRENCH: &[(&str, &str)] = &[
    ("cli.ready", "Prêt."),
    ("cli.cancelled", "Annulé."),
    ("cli.approval_required", "Approbation requise pour {tool}."),
    ("cli.approval_granted", "{tool} approuvé."),
    ("cli.approval_denied", "{tool} refusé."),
    ("cli.run_failed", "L'exécution {run} a échoué : {reason}"),
    ("cli.no_model", "Aucun modèle n'est configuré."),
    ("cli.goodbye", "Au revoir."),
    ("tool.completed", "{tool} terminé en {ms} ms."),
    ("tool.failed", "{tool} a échoué : {reason}"),
    ("session.saved", "Session enregistrée."),
    ("session.none", "Aucune session sélectionnée."),
    ("error.invalid_argument", "Argument invalide : {argument}"),
    ("error.permission_denied", "Permission refusée : {reason}"),
];

const GERMAN: &[(&str, &str)] = &[
    ("cli.ready", "Bereit."),
    ("cli.cancelled", "Abgebrochen."),
    ("cli.approval_required", "Freigabe für {tool} erforderlich."),
    ("cli.approval_granted", "{tool} freigegeben."),
    ("cli.approval_denied", "{tool} abgelehnt."),
    ("cli.run_failed", "Lauf {run} fehlgeschlagen: {reason}"),
    ("cli.no_model", "Es ist kein Modell konfiguriert."),
    ("cli.goodbye", "Auf Wiedersehen."),
    ("tool.completed", "{tool} in {ms} ms abgeschlossen."),
    ("tool.failed", "{tool} fehlgeschlagen: {reason}"),
    ("session.saved", "Sitzung gespeichert."),
    ("session.none", "Keine Sitzung ausgewählt."),
    ("error.invalid_argument", "Ungültiges Argument: {argument}"),
    ("error.permission_denied", "Zugriff verweigert: {reason}"),
];

const HINDI: &[(&str, &str)] = &[
    ("cli.ready", "तैयार।"),
    ("cli.cancelled", "रद्द किया गया।"),
    ("cli.approval_required", "{tool} के लिए स्वीकृति आवश्यक है।"),
    ("cli.approval_granted", "{tool} स्वीकृत।"),
    ("cli.approval_denied", "{tool} अस्वीकृत।"),
    ("cli.run_failed", "रन {run} विफल: {reason}"),
    ("cli.no_model", "कोई मॉडल कॉन्फ़िगर नहीं है।"),
    ("cli.goodbye", "अलविदा।"),
    ("tool.completed", "{tool} {ms} ms में पूरा हुआ।"),
    ("tool.failed", "{tool} विफल: {reason}"),
    ("session.saved", "सत्र सहेजा गया।"),
    ("session.none", "कोई सत्र चयनित नहीं है।"),
    ("error.invalid_argument", "अमान्य तर्क: {argument}"),
    ("error.permission_denied", "अनुमति अस्वीकृत: {reason}"),
];

const CHINESE: &[(&str, &str)] = &[
    ("cli.ready", "就绪。"),
    ("cli.cancelled", "已取消。"),
    ("cli.approval_required", "{tool} 需要批准。"),
    ("cli.approval_granted", "已批准 {tool}。"),
    ("cli.approval_denied", "已拒绝 {tool}。"),
    ("cli.run_failed", "运行 {run} 失败：{reason}"),
    ("cli.no_model", "未配置模型。"),
    ("cli.goodbye", "再见。"),
    ("tool.completed", "{tool} 在 {ms} 毫秒内完成。"),
    ("tool.failed", "{tool} 失败：{reason}"),
    ("session.saved", "会话已保存。"),
    ("session.none", "未选择会话。"),
    ("error.invalid_argument", "无效参数：{argument}"),
    ("error.permission_denied", "权限被拒绝：{reason}"),
];

const JAPANESE: &[(&str, &str)] = &[
    ("cli.ready", "準備完了。"),
    ("cli.cancelled", "キャンセルしました。"),
    ("cli.approval_required", "{tool} の承認が必要です。"),
    ("cli.approval_granted", "{tool} を承認しました。"),
    ("cli.approval_denied", "{tool} を拒否しました。"),
    ("cli.run_failed", "実行 {run} が失敗しました: {reason}"),
    ("cli.no_model", "モデルが設定されていません。"),
    ("cli.goodbye", "さようなら。"),
    ("tool.completed", "{tool} が {ms} ミリ秒で完了しました。"),
    ("tool.failed", "{tool} が失敗しました: {reason}"),
    ("session.saved", "セッションを保存しました。"),
    ("session.none", "セッションが選択されていません。"),
    ("error.invalid_argument", "無効な引数: {argument}"),
    ("error.permission_denied", "権限が拒否されました: {reason}"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn locale(tag: &str) -> Locale {
        Locale::parse(tag).expect("a valid tag")
    }

    #[test]
    fn a_region_is_dropped_for_lookup() {
        assert_eq!(locale("en-US").language(), "en");
        assert_eq!(locale("zh_CN").language(), "zh");
        assert_eq!(locale("en-US").tag(), "en-US");
    }

    #[test]
    fn a_malformed_tag_is_refused() {
        assert!(Locale::parse("").is_none());
        assert!(Locale::parse("123").is_none());
        assert!(Locale::parse("-").is_none());
    }

    #[test]
    fn every_builtin_catalog_covers_the_english_keys() {
        let english = Catalog::builtin(locale("en")).unwrap();
        for tag in ["es", "fr", "de", "hi", "zh", "ja"] {
            let catalog = Catalog::builtin(locale(tag)).expect("a built-in catalog");
            for key in english.messages.keys() {
                assert!(catalog.get(key).is_some(), "{tag} is missing `{key}`");
            }
        }
    }

    #[test]
    fn a_translation_is_used_when_it_exists() {
        let translator = Translator::for_locale(&locale("es"));
        assert_eq!(translator.translate("cli.ready"), "Listo.");
    }

    #[test]
    fn an_untranslated_key_falls_back_to_english() {
        let mut catalog = Catalog::new(locale("xx"));
        catalog.insert("cli.ready", "Ready-ish.");
        let translator = Translator::english().with_catalog(catalog);
        assert_eq!(translator.translate("cli.ready"), "Ready-ish.");
        assert_eq!(translator.translate("cli.goodbye"), "Goodbye.");
    }

    #[test]
    fn an_unknown_locale_keeps_the_english_interface() {
        let translator = Translator::for_locale(&locale("xx"));
        assert_eq!(translator.locale().language(), "en");
        assert_eq!(translator.translate("cli.ready"), "Ready.");
    }

    #[test]
    fn an_unknown_key_is_returned_verbatim() {
        let translator = Translator::english();
        assert_eq!(translator.translate("no.such.key"), "no.such.key");
    }

    #[test]
    fn placeholders_are_filled() {
        let translator = Translator::for_locale(&locale("en"));
        assert_eq!(
            translator.format("cli.approval_required", &[("tool", "shell_exec")]),
            "Approval required for shell_exec."
        );
    }

    #[test]
    fn an_unknown_placeholder_is_left_visible() {
        let rendered = interpolate("run {run} failed: {reason}", &[("run", "r-1")]);
        assert_eq!(rendered, "run r-1 failed: {reason}");
    }

    #[test]
    fn a_custom_catalog_parses_only_a_string_map() {
        let catalog = Catalog::from_json(
            locale("en"),
            r#"{"cli.ready":"Up.","tool.completed":"{tool} is done."}"#,
        )
        .unwrap();
        assert_eq!(catalog.get("cli.ready"), Some("Up."));
        assert!(Catalog::from_json(locale("en"), r#"{"cli.ready":1}"#).is_err());
        assert!(Catalog::from_json(locale("en"), "[]").is_err());
    }
}
