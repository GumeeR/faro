//! Lo que no se le puede preguntar a Node ni a Chromium, y las entradas hostiles.

use faro_base::rng::check;
use faro_unicode::*;

#[test]
fn propiedades_sueltas() {
    assert_eq!(bidi_class('א'), BidiClass::Right);
    assert_eq!(bidi_class('٣'), BidiClass::ArabicNumber);
    assert_eq!(mirrored('('), Some(')'));
    assert_eq!(mirrored('a'), None);
    assert_eq!(east_asian_width('漢'), Width::Wide);
    assert_eq!(east_asian_width('ｱ'), Width::Halfwidth);
    assert_eq!(combining_class('\u{301}'), 230);
    assert_eq!(joining_type('ب'), JoiningType::Dual);
    assert_eq!(joining_type('د'), JoiningType::Right);
    assert_eq!(Script::Latin.code(), "Latn");
    assert!(Property::all().iter().all(|&p| !has_property('\u{e000}', p) || p == Property::GraphemeBase));
    assert!(is_id_start('ñ') && !is_id_start('1') && is_id_continue('1') && !is_id_continue('-') && !is_id_start('_'));
}

#[test]
fn titulos_y_plegado() {
    for (word, title) in [("ﬁn", "Fin"), ("ŉa", "ʼNa"), ("ᾳ", "ᾼ"), ("éxito", "Éxito"), ("1a", "1a"), ("", "")]
    {
        assert_eq!(capitalize_word(word, CaseLanguage::Other), title);
    }
    assert_eq!(capitalize_word("izmir", CaseLanguage::Turkic), "İzmir");
    assert_eq!(capitalize_word("ijs", CaseLanguage::Other), "Ijs");
    for (a, b) in [("ΜΆΪΟΣ", "μάϊος"), ("ﬀ", "FF"), ("İ", "i\u{307}"), ("ẞ", "ss")] {
        assert_eq!(fold(a), fold(b), "{a} {b}");
    }
    for c in ('\0'..=char::MAX).filter(|&c| fold_simple(c) != c) {
        assert!(unfold_simple(fold_simple(c)).any(|other| other == c), "{c}");
    }
}

#[test]
fn conjuntos() {
    check("conjuntos", 300, |rng| {
        let mut random_set = || {
            CodePointSet::from_ranges((0..rng.below(6)).map(|_| {
                let first = rng.below(60) as u32;
                (first, first + rng.below(9) as u32)
            }))
        };
        let (a, b) = (random_set(), random_set());
        let mut inserted = CodePointSet::new();
        b.ranges().iter().rev().for_each(|&(first, last)| inserted.insert(first, last));
        assert_eq!(inserted, b);
        for c in 0..80 {
            let (in_a, in_b) = (a.contains(c), b.contains(c));
            assert_eq!(a.union(&b).contains(c), in_a || in_b);
            assert_eq!(a.intersection(&b).contains(c), in_a && in_b);
            assert_eq!(a.difference(&b).contains(c), in_a && !in_b);
            assert_eq!(a.complement().contains(c), !in_a);
        }
        assert_eq!(a.complement().complement(), a);
    });
}

/// Un texto con caracteres de los que tienen reglas propias.
fn random_text(rng: &mut faro_base::Rng) -> String {
    let pool: Vec<char> = "a1 .-\n\r\t(\"א(ب٣\u{301}\u{300}\u{200d}\u{200b}\u{202e}\u{2067}\u{2069}\u{202c}🇪🇸👩🏽漢가ᄀ\u{1161}ักक\u{94d}Σİß\u{3000}«»%$"
        .chars()
        .collect();
    (0..rng.below(40))
        .map(|_| {
            if rng.chance(0.1) { char::from_u32(rng.below(0x11_0000) as u32).unwrap_or('x') } else { *rng.pick(&pool) }
        })
        .collect()
}

#[test]
fn ni_panicos_ni_incoherencias_con_basura() {
    check("basura", 20_000, |rng| {
        let text = random_text(rng);
        let options = LineBreakOptions {
            word_break: *rng.pick(&[WordBreak::Normal, WordBreak::BreakAll, WordBreak::KeepAll]),
            strictness: *rng.pick(&[Strictness::Loose, Strictness::Normal, Strictness::Strict, Strictness::Anywhere]),
        };
        let breaks = line_breaks(&text, &[(0..text.len() / 2, options)]);
        assert!(breaks.windows(2).all(|w| w[0].at < w[1].at));
        assert!(breaks.iter().all(|b| b.at > 0 && b.at < text.len() && text.is_char_boundary(b.at)));

        let levels = bidi_levels(
            &text,
            *rng.pick(&[BaseDirection::LeftToRight, BaseDirection::RightToLeft, BaseDirection::Auto]),
        );
        assert_eq!(levels.len(), text.len());
        let mut order = visual_order(&levels);
        order.sort_unstable();
        assert!(order.into_iter().eq(0..text.len()));

        assert_eq!(graphemes(&text).collect::<String>(), text);
        assert_eq!(words(&text).map(|w| w.text).collect::<String>(), text);
        for form in [Form::Nfc, Form::Nfd, Form::Nfkc, Form::Nfkd] {
            let once = normalize(&text, form);
            assert!(is_normalized(&once, form));
        }
        assert_eq!(nfc(&nfd(&text)), nfc(&text));
        let other = random_text(rng);
        assert_eq!(Collator::default().compare(&text, &other), Collator::default().compare(&other, &text).reverse());
        assert_eq!(Collator::default().compare(&text, &nfd(&text)), std::cmp::Ordering::Equal);
    });
}

/// Cada caso repite un trozo que obliga a mirar lejos. Si algo costara el cuadrado, tardaría minutos.
#[test]
fn textos_largos_en_tiempo_lineal() {
    for piece in [
        "\u{301}",
        "(",
        "א(",
        "a)",
        "\u{2067}",
        "\u{2067}\u{2069}",
        "🇪",
        "👩\u{200d}",
        "क\u{94d}",
        "a.",
        "1,",
        "“ ",
        "$(",
        "€(\u{301}",
        "\u{202e}",
        " ",
        "Σ",
        "e\u{301}\u{327}",
    ] {
        let text = piece.repeat(40_000);
        line_breaks(&text, &[]);
        let levels = bidi_levels(&text, BaseDirection::Auto);
        visual_order(&levels[..levels.len().min(2000)]);
        graphemes(&text).count();
        words(&text).count();
        nfkc(&text);
        Collator::default().compare(&text, &text[..text.len() - piece.len()]);
    }
}
