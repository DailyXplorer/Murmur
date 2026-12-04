use super::*;
use crate::audio_toolkit::{apply_custom_words_counted, normalize_transcription_output};

fn check(pass: impl Fn(&str) -> String, corpus: &[(&str, &str)]) {
    let failures: Vec<String> = corpus
        .iter()
        .filter_map(|(input, expected)| {
            let got = pass(input);
            (got != *expected).then(|| format!("{input:?}: got {got:?}, want {expected:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

fn unchanged<'a>(texts: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    texts.iter().map(|text| (*text, *text)).collect()
}

#[test]
fn french_typography_standard_corpus() {
    let pass = |text: &str| after_cleanup(text, PassLanguage::Fr(FrenchVariant::Standard));
    let cases: &[(&str, &str)] = &[
        // Plain spaces before high punctuation.
        ("Tu viens ?", "Tu viens\u{202f}?"),
        ("C'est génial !", "C'est génial\u{202f}!"),
        ("Oui ; mais non.", "Oui\u{202f}; mais non."),
        ("Note : demain.", "Note\u{00a0}: demain."),
        // Missing spaces (e.g. from AI cleanup or English-style punctuation).
        ("Tu viens?", "Tu viens\u{202f}?"),
        ("C'est génial!", "C'est génial\u{202f}!"),
        ("Oui; mais non.", "Oui\u{202f}; mais non."),
        ("Note: demain.", "Note\u{00a0}: demain."),
        ("Note:", "Note\u{00a0}:"),
        // Existing wrong non-breaking space normalized to the right one.
        ("Tu viens\u{00a0}?", "Tu viens\u{202f}?"),
        ("Note\u{202f}: demain.", "Note\u{00a0}: demain."),
        // Never double spaces.
        ("Tu viens  ?", "Tu viens\u{202f}?"),
        ("Tu viens \u{202f}?", "Tu viens\u{202f}?"),
        ("Note   : demain.", "Note\u{00a0}: demain."),
        ("Note \u{00a0}: demain.", "Note\u{00a0}: demain."),
        ("«  bonjour  »", "«\u{202f}bonjour\u{202f}»"),
        ("«\u{00a0} bonjour \u{00a0}»", "«\u{202f}bonjour\u{202f}»"),
        // Guillemets.
        ("Il a dit « bonjour ».", "Il a dit «\u{202f}bonjour\u{202f}»."),
        ("Il a dit «bonjour».", "Il a dit «\u{202f}bonjour\u{202f}»."),
        (
            "Il a dit : « Tu viens ? »",
            "Il a dit\u{00a0}: «\u{202f}Tu viens\u{202f}?\u{202f}»",
        ),
        (
            "Il a dit: «Tu viens?»",
            "Il a dit\u{00a0}: «\u{202f}Tu viens\u{202f}?\u{202f}»",
        ),
        (
            "« Bonjour ! » : c'est parti.",
            "«\u{202f}Bonjour\u{202f}!\u{202f}»\u{00a0}: c'est parti.",
        ),
        (
            "« « Citation » »",
            "«\u{202f}«\u{202f}Citation\u{202f}»\u{202f}»",
        ),
        // Repeated punctuation stays grouped without inner space.
        ("Quoi ?!", "Quoi\u{202f}?!"),
        ("Quoi?!", "Quoi\u{202f}?!"),
        ("Non !!", "Non\u{202f}!!"),
        ("Vraiment ???", "Vraiment\u{202f}???"),
        ("Attends… ?", "Attends…\u{202f}?"),
        ("Attends... !", "Attends...\u{202f}!"),
        ("Vraiment ?...", "Vraiment\u{202f}?..."),
        ("Vraiment ?…", "Vraiment\u{202f}?…"),
        // Closing delimiters, units, markdown emphasis and code before punctuation.
        ("(vraiment ?)", "(vraiment\u{202f}?)"),
        ("(vraiment) ?", "(vraiment)\u{202f}?"),
        ("\"Tu viens ?\"", "\"Tu viens\u{202f}?\""),
        ("“Tu viens ?”", "“Tu viens\u{202f}?”"),
        ("Prix : 12,50 € ; TVA : 20 % !", "Prix\u{00a0}: 12,50 €\u{202f}; TVA\u{00a0}: 20 %\u{202f}!"),
        ("**Important** : lis ceci !", "**Important**\u{00a0}: lis ceci\u{202f}!"),
        ("**Vraiment ?**", "**Vraiment\u{202f}?**"),
        (
            "Utilise `foo: bar` : ça marche !",
            "Utilise `foo: bar`\u{00a0}: ça marche\u{202f}!",
        ),
        // Multiline and lists.
        (
            "Voici les points :\n- premier ;\n- deuxième !",
            "Voici les points\u{00a0}:\n- premier\u{202f};\n- deuxième\u{202f}!",
        ),
        // Protected constructs mixed with French prose.
        (
            "Voir https://example.com/docs?page=2#top : c'est utile !",
            "Voir https://example.com/docs?page=2#top\u{00a0}: c'est utile\u{202f}!",
        ),
        (
            "Tu connais https://example.com ?",
            "Tu connais https://example.com\u{202f}?",
        ),
        (
            "Regarde (https://example.com/a?b=1) !",
            "Regarde (https://example.com/a?b=1)\u{202f}!",
        ),
        (
            "Lien : «https://example.com/a:b»",
            "Lien\u{00a0}: «\u{202f}https://example.com/a:b\u{202f}»",
        ),
        (
            "Écris à contact@example.com !",
            "Écris à contact@example.com\u{202f}!",
        ),
        (
            "Écris à contact@example.com!",
            "Écris à contact@example.com\u{202f}!",
        ),
        (
            "Rendez-vous à 12:30 : tu viens ?",
            "Rendez-vous à 12:30\u{00a0}: tu viens\u{202f}?",
        ),
        (
            "Ouvre C:\\Users\\Jane\\rapport.pdf : ligne 42 !",
            "Ouvre C:\\Users\\Jane\\rapport.pdf\u{00a0}: ligne 42\u{202f}!",
        ),
        (
            "Ouvre /etc/hosts : il manque une ligne !",
            "Ouvre /etc/hosts\u{00a0}: il manque une ligne\u{202f}!",
        ),
        (
            "Lis src/main.rs:42 ?",
            "Lis src/main.rs:42\u{202f}?",
        ),
        ("Oui/non ?", "Oui/non\u{202f}?"),
        ("Oui/non?", "Oui/non\u{202f}?"),
        ("été/hiver :", "été/hiver\u{00a0}:"),
        ("aééxxxx ?", "aééxxxx\u{202f}?"),
        (
            "[clique ici !](https://example.com/a?b=1)",
            "[clique ici\u{202f}!](https://example.com/a?b=1)",
        ),
        (
            "Exemple :\n```rust\nfn main() {\n    println!(\"a: b?\");\n}\n```\nÇa marche ?",
            "Exemple\u{00a0}:\n```rust\nfn main() {\n    println!(\"a: b?\");\n}\n```\nÇa marche\u{202f}?",
        ),
        ("Super :) tu viens ?", "Super :) tu viens\u{202f}?"),
    ];
    check(pass, cases);

    // Idempotent: a second pass changes nothing.
    for (_, expected) in cases {
        assert_eq!(pass(expected), *expected, "not idempotent: {expected:?}");
    }
}

#[test]
fn french_typography_regional_variants() {
    let ca = |text: &str| after_cleanup(text, PassLanguage::Fr(FrenchVariant::Canada));
    let ch = |text: &str| after_cleanup(text, PassLanguage::Fr(FrenchVariant::Switzerland));

    let ca_cases: &[(&str, &str)] = &[
        ("Tu viens ?", "Tu viens?"),
        ("Tu viens\u{202f}?", "Tu viens?"),
        ("Tu viens\u{00a0}?", "Tu viens?"),
        ("Tu viens?", "Tu viens?"),
        ("C'est génial !", "C'est génial!"),
        ("Oui ; mais non.", "Oui; mais non."),
        ("Quoi ?!", "Quoi?!"),
        ("Note : demain.", "Note\u{00a0}: demain."),
        ("Note: demain.", "Note\u{00a0}: demain."),
        (
            "Il a dit « bonjour ».",
            "Il a dit «\u{202f}bonjour\u{202f}».",
        ),
        (
            "Il a dit «\u{00a0}bonjour\u{00a0}».",
            "Il a dit «\u{00a0}bonjour\u{00a0}».",
        ),
        (
            "Il a dit : « Tu viens ? »",
            "Il a dit\u{00a0}: «\u{202f}Tu viens?\u{202f}»",
        ),
        (
            "Voir https://example.com:8080/a?b=1",
            "Voir https://example.com:8080/a?b=1",
        ),
    ];
    check(ca, ca_cases);
    for (_, expected) in ca_cases {
        assert_eq!(
            ca(expected),
            *expected,
            "fr-CA not idempotent: {expected:?}"
        );
    }

    let ch_cases: &[(&str, &str)] = &[
        ("Tu viens ?", "Tu viens\u{202f}?"),
        ("C'est génial !", "C'est génial\u{202f}!"),
        ("Oui ; mais non.", "Oui\u{202f}; mais non."),
        ("Note : demain.", "Note\u{202f}: demain."),
        ("Note: demain.", "Note\u{202f}: demain."),
        ("Note\u{00a0}: demain.", "Note\u{202f}: demain."),
        (
            "Il a dit « bonjour ».",
            "Il a dit «\u{202f}bonjour\u{202f}».",
        ),
        (
            "Il a dit «\u{00a0}bonjour\u{00a0}».",
            "Il a dit «\u{00a0}bonjour\u{00a0}».",
        ),
        (
            "Il a dit : « Tu viens ? »",
            "Il a dit\u{202f}: «\u{202f}Tu viens\u{202f}?\u{202f}»",
        ),
    ];
    check(ch, ch_cases);
    for (_, expected) in ch_cases {
        assert_eq!(
            ch(expected),
            *expected,
            "fr-CH not idempotent: {expected:?}"
        );
    }
}

#[test]
fn french_typography_must_not_change_corpus() {
    let unchanged_cases = unchanged(&[
        // Already formatted (standard French).
        "Tu viens\u{202f}?",
        "C'est génial\u{202f}!",
        "Oui\u{202f}; mais non.",
        "Note\u{00a0}: demain.",
        "Il a dit «\u{202f}bonjour\u{202f}».",
        "Il a dit «\u{00a0}bonjour\u{00a0}».",
        // URLs and URIs.
        "https://example.com",
        "http://localhost:8080/api/v1?foo=bar&baz=1#top",
        "https://example.com/a;b?c=1:2!3",
        "ftp://files.example.com:21/dir",
        "www.example.com/search?q=test&lang=fr",
        "mailto:contact@example.com?subject=Bonjour!",
        "tel:+33123456789",
        "urn:isbn:0451450523",
        "data:text/plain;charset=utf-8,hello!",
        "about:blank",
        "(https://fr.wikipedia.org/wiki/France_(pays))",
        // E-mail addresses.
        "contact@example.com",
        "jane.doe+tag@sub.example.org",
        "user!name@example.com",
        // File paths.
        "C:\\Users\\Jane\\Documents\\rapport.pdf",
        "D:/projets/app/main.rs",
        "/usr/local/bin/murmur",
        "/tmp/dir:1/file!2.txt",
        "~/Documents/notes:v2.md",
        "./scripts/run.sh",
        "../src/lib.rs:42:10",
        "src/main.rs:42: error",
        // Times, ratios, numbers, addresses.
        "12:30",
        "09:05",
        "9:00",
        "14:30:00",
        "De 9:00 à 17:30.",
        "Format 16:9 ou 4:3.",
        "Échelle 1:100 et ratio 3:2.",
        "Le prix est de 3,14 € et 1 000 € (100 %).",
        "Adresse IPv6 2001:db8::1 et MAC 00:1A:2B:3C:4D:5E.",
        "Image ubuntu:22.04 sur localhost:3000.",
        // Code spans, fenced blocks, operators, HTML entities.
        "Tape `a ? b : c;` dans le terminal.",
        "Utilise ``a ` b : c!`` ici.",
        "```rust\nfn main() {\n    let x = a ? b : c;\n    println!(\"ok!\");\n}\n```",
        "~~~\na: b;\nc? d!\n~~~",
        "Utilise std::collections::HashMap.",
        "Condition a != b et x !== y et x := 1.",
        "Option a?.b et a?:b et println!(\"ok\") et vec![1].",
        "Motif file?*.txt et PATH=a;b;c et foo:bar.",
        "Entités &nbsp; et &amp; et &#39; et &#x202F;.",
        // Emoticons.
        "Super :) on se voit demain ;)",
        "Oui :-) et :-D et :D et :P et :/",
        "Dommage :( ou :-( ou ;-)",
        "Inversé (: et Oh ):",
        // Leading/standalone/empty punctuation.
        "«»",
        "« »",
        "? quoi",
        "!important",
        ": note",
        "Ligne un\n: définition",
        "* : élément",
        "Plain text with no high punctuation at all.",
    ]);

    for variant in [
        FrenchVariant::Standard,
        FrenchVariant::Canada,
        FrenchVariant::Switzerland,
    ] {
        // Variant-specific already-formatted rows only apply to Standard.
        let cases: Vec<(&str, &str)> = unchanged_cases
            .iter()
            .copied()
            .filter(|(text, _)| {
                variant == FrenchVariant::Standard
                    || (!text.contains('\u{202f}') && !text.contains('\u{00a0}'))
            })
            .collect();
        check(
            |text| after_cleanup(text, PassLanguage::Fr(variant)),
            &cases,
        );
    }
}

#[test]
fn english_is_untouched_by_after_cleanup() {
    let en = |text: &str| after_cleanup(text, PassLanguage::En);
    check(
        en,
        &unchanged(&[
            "Are you coming?",
            "Great!",
            "Yes; no.",
            "Note: tomorrow.",
            "She said « hello ».",
        ]),
    );
}

#[test]
fn custom_words_normalise_spaces_and_after_cleanup_restores_french_typography() {
    let raw = "Tu viens\u{202f}?";
    let custom_words = vec!["Max".to_string()];
    let (after_dict, fixes) =
        apply_custom_words_counted(&normalize_transcription_output(raw), &custom_words, 0.18);
    assert_eq!(after_dict, "Tu viens ?");
    assert_eq!(fixes, 0);

    let lang = detect("fr-FR", &after_dict).expect("fr-FR detected");
    let after_pre = before_cleanup(&after_dict, lang);
    let final_text = after_cleanup(&raw_only(&after_pre, lang), lang);
    assert_eq!(final_text, "Tu viens\u{202f}?");
}

#[test]
fn french_quotes_and_spoken_punctuation_compose_with_typography() {
    let run = |text: &str, setting: &str| {
        let lang = detect(setting, text).expect("french");
        let pre = before_cleanup(text, lang);
        after_cleanup(&raw_only(&pre, lang), lang)
    };
    assert_eq!(
        run(
            "Il a dit ouvrez les guillemets tu viens point d'interrogation fermez les guillemets",
            "fr-FR"
        ),
        "Il a dit «\u{202f}tu viens\u{202f}?\u{202f}»"
    );
    assert_eq!(
        run(
            "Il a dit ouvrez les guillemets tu viens point d'interrogation fermez les guillemets",
            "fr-CA"
        ),
        "Il a dit «\u{202f}tu viens?\u{202f}»"
    );
    assert_eq!(
        run(
            "Il a dit ouvrez les guillemets c'est génial point d'exclamation fermez les guillemets",
            "fr-CH"
        ),
        "Il a dit «\u{202f}c'est génial\u{202f}!\u{202f}»"
    );
}
