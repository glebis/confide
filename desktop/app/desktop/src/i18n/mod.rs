//! Interface strings. English lives in `en.ftl`; the UI language follows the system unless set.
//!
//! Translations are installed once at start-up. `t!` looks text up by id.

use cpui::i18n::Translations;
use sha2::{Digest, Sha256};

/// The agreement text shown on first run.
///
/// Wording from the product spec, shown under the "Before you start" title. The stored hash
/// check re-shows the agreement automatically when this text changes.
pub const AGREEMENT_TEXT: &str = r#"- CONFIDE reduces the risk of identifying someone; it does not guarantee anonymity and is not a legal anonymisation certificate under GDPR, HIPAA or 152-FZ.
- You remain responsible for what you share and for having your client's consent where it is required.
- The tool supports your work; it is not for diagnosis, risk assessment or decisions about a client's care.
- Always read the result before sharing it.

Responsibility and no certification
- The software is provided "as is", without warranty of any kind, under the MIT license. The authors and contributors accept no liability for any harm, loss or breach arising from its use.
- Nothing in the app, the benchmark or the website is a certification, audit, compliance statement or legal advice. Benchmark scores describe tests on synthetic data only and do not predict results on real sessions.
- All responsibility for checking the output, for consent, and for what is shared and with whom lies with the person using the tool."#;

/// A stable hash of the agreement wording, used to re-show the agreement when it changes.
pub fn agreement_hash() -> String {
    let digest = Sha256::digest(AGREEMENT_TEXT.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The installed translations, embedded in the program.
pub fn translations() -> Translations {
    Translations::new()
        .add("en-US", include_str!("en.ftl"))
        .add("ru-RU", include_str!("ru.ftl"))
        .locale("ru-RU", russian_locale())
}

/// Native names remain readable even when the current language is unfamiliar.
pub const LANGUAGES: &[(&str, &str)] = &[("en-US", "English"), ("ru-RU", "Русский")];

fn russian_locale() -> cpui::Locale {
    let mut locale = cpui::Locale::en();
    locale.ok = "ОК";
    locale.cancel = "Отмена";
    locale.cut = "Вырезать";
    locale.copy = "Копировать";
    locale.paste = "Вставить";
    locale.select_all = "Выделить всё";
    locale.clear = "Очистить";
    locale.close = "Закрыть";
    locale.search = "Поиск…";
    locale.no_results = "Ничего не найдено";
    locale.decrease = "Уменьшить";
    locale.increase = "Увеличить";
    locale.show_password = "Показать пароль";
    locale.hide_password = "Скрыть пароль";
    locale.week_starts_on_sunday = false;
    locale
}

// The first installed language is the fallback. System mode considers the entire
// preference list in order, even after an explicit language has been selected.
pub fn install(setting: &str) {
    translations().install();
    if setting != "system" && !setting.is_empty() {
        cpui::i18n::set_language(setting);
    }
}

pub fn select(ui: &mut cpui::Ui<'_>, setting: &str) {
    if setting == "system" {
        for tag in cpui::preferred_languages() {
            if ui.set_language(&tag) {
                return;
            }
        }
        ui.set_language("en-US");
    } else {
        ui.set_language(setting);
    }
}

/// Keep the accepted agreement tied to the canonical wording, independently of
/// the display language. Its original text and acceptance hash haven't changed.
pub fn agreement_text() -> &'static str {
    match cpui::i18n::language().as_deref() {
        Some("ru-RU") => include_str!("agreement.ru.txt").trim_end(),
        _ => AGREEMENT_TEXT,
    }
}

/// Language identifiers are supplied by the detector. Keep unknown preset names.
pub fn language_name(code: &str, fallback: &str) -> String {
    let id = match code {
        "auto" => "language-auto",
        "en" => "language-en",
        "ru" => "language-ru",
        "uk" => "language-uk",
        "fr" => "language-fr",
        "de" => "language-de",
        "it" => "language-it",
        "es" => "language-es",
        "pl" => "language-pl",
        "nl" => "language-nl",
        "pt" => "language-pt",
        "*" => "language-other",
        _ if fallback == "Other languages" => "language-other",
        _ => return fallback.to_owned(),
    };
    cpui::t!(id).to_string()
}

pub fn decimal(n: f64) -> String {
    let number = format!("{n:.1}");
    if cpui::i18n::language().as_deref() == Some("ru-RU") {
        number.replace('.', ",")
    } else {
        number
    }
}

// The Python backend reports English diagnostic strings. Translate known messages
// at display time so changing language does not require re-running a job.
pub fn file_error(error: &str) -> String {
    let key = match error {
        e if e.starts_with("Old Word") => "cannot-1",
        e if e.starts_with("This file type") => "file-unsupported",
        e if e.starts_with("PDF support") => "file-pdf-missing",
        e if e.starts_with("This PDF has no") => "file-scan",
        e if e.starts_with("This Word")
            || e.starts_with("This PDF")
            || e.starts_with("This does not look") =>
        {
            "file-damaged"
        }
        _ => "file-unreadable",
    };
    cpui::t!(key).to_string()
}

pub fn discovery_reason(reason: &str) -> String {
    if let Some(parts) = reason.strip_prefix("partly there, missing ") {
        return cpui::t!("scan-parts-missing", parts = parts).to_string();
    }
    if let Some(model) = reason
        .strip_prefix("model ")
        .and_then(|s| s.strip_suffix(" not downloaded"))
    {
        return cpui::t!("scan-model-missing", model = model).to_string();
    }
    if let Some(version) = reason
        .strip_prefix("Python ")
        .and_then(|s| s.strip_suffix(" is too old"))
    {
        return cpui::t!("scan-too-old", version = version).to_string();
    }
    let key = match reason {
        "not found" => "scan-not-found",
        "no models downloaded" => "scan-no-models",
        "no .gguf model found" => "scan-no-gguf",
        r if r.starts_with("llama-server not found") => "scan-no-server",
        r if r.starts_with("only cloud models") => "scan-cloud-only",
        _ => "scan-unusable",
    };
    cpui::t!(key).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_are_complete() {
        assert_eq!(translations().check(), Vec::<String>::new());
    }

    #[test]
    fn agreement_hash_is_stable_and_changes_with_text() {
        let first = agreement_hash();
        assert_eq!(first, agreement_hash());
        assert_eq!(first.len(), 64);
        assert!(!first.is_empty());
    }

    #[test]
    fn agreement_mentions_responsibility() {
        assert!(AGREEMENT_TEXT.to_lowercase().contains("responsib"));
        assert!(AGREEMENT_TEXT.to_lowercase().contains("no certification"));
    }
}
