//! Números escritos en las numeraciones predefinidas de CSS (CSS Counter Styles 3 §6 y §7).

/// Cómo se forma un número.
#[derive(Clone, Copy)]
enum System {
    /// Con cifras, como el decimal.
    Numeric([char; 10]),
    /// a, b… z, aa, ab…
    Alphabetic(&'static str),
    /// Sumando símbolos, como los romanos, hasta un máximo.
    Additive(&'static [(i32, &'static str)], i32),
    /// Un símbolo por número, y luego se acaban.
    Fixed(&'static str),
    /// Chino, japonés y coreano: cifras y unidades de diez, cien y mil.
    EastAsian(&'static EastAsian),
}

struct EastAsian {
    digits: [&'static str; 10],
    /// Diez, cien, mil y diez mil.
    units: [&'static str; 4],
    negative: &'static str,
    /// El uno no se escribe delante de las unidades: 10 es «十» y no «一十».
    drops_one: Drops,
    /// Los ceros intermedios se escriben una vez.
    writes_zero: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Drops {
    Never,
    /// Solo del 10 al 19.
    Teens,
    /// Siempre que la unidad no sea diez mil.
    Always,
}

const ROMAN: &[(i32, &str)] = &[
    (1000, "m"),
    (900, "cm"),
    (500, "d"),
    (400, "cd"),
    (100, "c"),
    (90, "xc"),
    (50, "l"),
    (40, "xl"),
    (10, "x"),
    (9, "ix"),
    (5, "v"),
    (4, "iv"),
    (1, "i"),
];
const UPPER_ROMAN: &[(i32, &str)] = &[
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];
const ARMENIAN: &[(i32, &str)] = &[
    (9000, "Ք"),
    (8000, "Փ"),
    (7000, "Ւ"),
    (6000, "Ց"),
    (5000, "Ր"),
    (4000, "Տ"),
    (3000, "Վ"),
    (2000, "Ս"),
    (1000, "Ռ"),
    (900, "Ջ"),
    (800, "Պ"),
    (700, "Չ"),
    (600, "Ո"),
    (500, "Շ"),
    (400, "Ն"),
    (300, "Յ"),
    (200, "Մ"),
    (100, "Ճ"),
    (90, "Ղ"),
    (80, "Ձ"),
    (70, "Հ"),
    (60, "Կ"),
    (50, "Ծ"),
    (40, "Խ"),
    (30, "Լ"),
    (20, "Ի"),
    (10, "Ժ"),
    (9, "Թ"),
    (8, "Ը"),
    (7, "Է"),
    (6, "Զ"),
    (5, "Ե"),
    (4, "Դ"),
    (3, "Գ"),
    (2, "Բ"),
    (1, "Ա"),
];
const GEORGIAN: &[(i32, &str)] = &[
    (10000, "ჵ"),
    (9000, "ჰ"),
    (8000, "ჯ"),
    (7000, "ჴ"),
    (6000, "ხ"),
    (5000, "ჭ"),
    (4000, "წ"),
    (3000, "ძ"),
    (2000, "ც"),
    (1000, "ჩ"),
    (900, "შ"),
    (800, "ყ"),
    (700, "ღ"),
    (600, "ქ"),
    (500, "ფ"),
    (400, "ჳ"),
    (300, "ტ"),
    (200, "ს"),
    (100, "რ"),
    (90, "ჟ"),
    (80, "პ"),
    (70, "ო"),
    (60, "ჲ"),
    (50, "ნ"),
    (40, "მ"),
    (30, "ლ"),
    (20, "კ"),
    (10, "ი"),
    (9, "თ"),
    (8, "ჱ"),
    (7, "ზ"),
    (6, "ვ"),
    (5, "ე"),
    (4, "დ"),
    (3, "გ"),
    (2, "ბ"),
    (1, "ა"),
];
const HEBREW: &[(i32, &str)] = &[
    (10000, "י׳"),
    (9000, "ט׳"),
    (8000, "ח׳"),
    (7000, "ז׳"),
    (6000, "ו׳"),
    (5000, "ה׳"),
    (4000, "ד׳"),
    (3000, "ג׳"),
    (2000, "ב׳"),
    (1000, "א׳"),
    (400, "ת"),
    (300, "ש"),
    (200, "ר"),
    (100, "ק"),
    (90, "צ"),
    (80, "פ"),
    (70, "ע"),
    (60, "ס"),
    (50, "נ"),
    (40, "מ"),
    (30, "ל"),
    (20, "כ"),
    (19, "יט"),
    (18, "יח"),
    (17, "יז"),
    (16, "טז"),
    (15, "טו"),
    (10, "י"),
    (9, "ט"),
    (8, "ח"),
    (7, "ז"),
    (6, "ו"),
    (5, "ה"),
    (4, "ד"),
    (3, "ג"),
    (2, "ב"),
    (1, "א"),
];

const CHINESE: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
const SIMPLIFIED: EastAsian = EastAsian {
    digits: CHINESE,
    units: ["十", "百", "千", "万"],
    negative: "负",
    drops_one: Drops::Teens,
    writes_zero: true,
};
const SIMPLIFIED_FORMAL: EastAsian = EastAsian {
    digits: ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"],
    units: ["拾", "佰", "仟", "万"],
    negative: "负",
    drops_one: Drops::Never,
    writes_zero: true,
};
const TRADITIONAL: EastAsian = EastAsian {
    digits: CHINESE,
    units: ["十", "百", "千", "萬"],
    negative: "負",
    drops_one: Drops::Teens,
    writes_zero: true,
};
const TRADITIONAL_FORMAL: EastAsian = EastAsian {
    digits: ["零", "壹", "貳", "參", "肆", "伍", "陸", "柒", "捌", "玖"],
    units: ["拾", "佰", "仟", "萬"],
    negative: "負",
    drops_one: Drops::Never,
    writes_zero: true,
};
const JAPANESE: EastAsian = EastAsian {
    digits: ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"],
    units: ["十", "百", "千", "万"],
    negative: "マイナス",
    drops_one: Drops::Always,
    writes_zero: false,
};
const JAPANESE_FORMAL: EastAsian = EastAsian {
    digits: ["零", "壱", "弐", "参", "四", "伍", "六", "七", "八", "九"],
    units: ["拾", "百", "阡", "萬"],
    negative: "マイナス",
    drops_one: Drops::Never,
    writes_zero: false,
};
const KOREAN: EastAsian = EastAsian {
    digits: ["영", "일", "이", "삼", "사", "오", "육", "칠", "팔", "구"],
    units: ["십", "백", "천", "만"],
    negative: "마이너스 ",
    drops_one: Drops::Never,
    writes_zero: false,
};
const KOREAN_HANJA: EastAsian = EastAsian {
    digits: CHINESE,
    units: ["十", "百", "千", "萬"],
    negative: "마이너스 ",
    drops_one: Drops::Always,
    writes_zero: false,
};
const KOREAN_HANJA_FORMAL: EastAsian = EastAsian {
    digits: ["零", "壹", "貳", "參", "四", "五", "六", "七", "八", "九"],
    units: ["拾", "百", "仟", "萬"],
    negative: "마이너스 ",
    drops_one: Drops::Never,
    writes_zero: false,
};

/// Diez cifras seguidas de Unicode a partir del cero.
fn digits(zero: char) -> System {
    System::Numeric(std::array::from_fn(|i| char::from_u32(zero as u32 + i as u32).unwrap_or('0')))
}

fn system(name: &str) -> Option<System> {
    Some(match name {
        "decimal" => digits('0'),
        "arabic-indic" => digits('\u{660}'),
        "persian" | "urdu" => digits('\u{6f0}'),
        "devanagari" => digits('\u{966}'),
        "bengali" => digits('\u{9e6}'),
        "gurmukhi" => digits('\u{a66}'),
        "gujarati" => digits('\u{ae6}'),
        "oriya" => digits('\u{b66}'),
        "tamil" => digits('\u{be6}'),
        "telugu" => digits('\u{c66}'),
        "kannada" => digits('\u{ce6}'),
        "malayalam" => digits('\u{d66}'),
        "thai" => digits('\u{e50}'),
        "lao" => digits('\u{ed0}'),
        "tibetan" => digits('\u{f20}'),
        "myanmar" => digits('\u{1040}'),
        "cambodian" | "khmer" => digits('\u{17e0}'),
        "mongolian" => digits('\u{1810}'),
        "cjk-decimal" => System::Numeric(['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九']),
        "lower-alpha" | "lower-latin" => System::Alphabetic("abcdefghijklmnopqrstuvwxyz"),
        "upper-alpha" | "upper-latin" => System::Alphabetic("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        "lower-greek" => System::Alphabetic("αβγδεζηθικλμνξοπρστυφχψω"),
        "hangul" => System::Alphabetic("가나다라마바사아자차카타파하"),
        "hangul-consonant" => System::Alphabetic("ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ"),
        "hiragana" => System::Alphabetic(
            "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん",
        ),
        "katakana" => System::Alphabetic(
            "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヰヱヲン",
        ),
        "hiragana-iroha" => System::Alphabetic(
            "いろはにほへとちりぬるをわかよたれそつねならむうゐのおくやまけふこえてあさきゆめみしゑひもせす",
        ),
        "katakana-iroha" => System::Alphabetic(
            "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセス",
        ),
        "lower-roman" => System::Additive(ROMAN, 3999),
        "upper-roman" => System::Additive(UPPER_ROMAN, 3999),
        "armenian" | "upper-armenian" => System::Additive(ARMENIAN, 9999),
        "georgian" => System::Additive(GEORGIAN, 19999),
        "hebrew" => System::Additive(HEBREW, 10999),
        "cjk-earthly-branch" => System::Fixed("子丑寅卯辰巳午未申酉戌亥"),
        "cjk-heavenly-stem" => System::Fixed("甲乙丙丁戊己庚辛壬癸"),
        "simp-chinese-informal" => System::EastAsian(&SIMPLIFIED),
        "simp-chinese-formal" => System::EastAsian(&SIMPLIFIED_FORMAL),
        "trad-chinese-informal" | "cjk-ideographic" => System::EastAsian(&TRADITIONAL),
        "trad-chinese-formal" => System::EastAsian(&TRADITIONAL_FORMAL),
        "japanese-informal" => System::EastAsian(&JAPANESE),
        "japanese-formal" => System::EastAsian(&JAPANESE_FORMAL),
        "korean-hangul-formal" => System::EastAsian(&KOREAN),
        "korean-hanja-informal" => System::EastAsian(&KOREAN_HANJA),
        "korean-hanja-formal" => System::EastAsian(&KOREAN_HANJA_FORMAL),
        _ => return None,
    })
}

/// Escribe un número. Los que una numeración no alcanza, y las numeraciones que no existen, salen en decimal.
pub(super) fn format(name: &str, value: i32) -> String {
    let special = match name {
        "decimal-leading-zero" => {
            let sign = if value < 0 { "-" } else { "" };
            Some(format!("{sign}{:02}", value.unsigned_abs()))
        }
        "lower-armenian" => write(system("armenian"), value).map(|text| text.to_lowercase()),
        _ => write(system(name), value),
    };
    special.unwrap_or_else(|| value.to_string())
}

fn write(system: Option<System>, value: i32) -> Option<String> {
    match system? {
        System::Numeric(digits) => {
            let text = value.unsigned_abs().to_string();
            let sign = if value < 0 { "-" } else { "" };
            Some(sign.chars().chain(text.bytes().map(|b| digits[usize::from(b - b'0')])).collect())
        }
        System::Alphabetic(letters) => {
            let letters: Vec<char> = letters.chars().collect();
            let mut rest = usize::try_from(value).ok().filter(|v| *v > 0)?;
            let mut out = Vec::new();
            while rest > 0 {
                rest -= 1;
                out.push(letters[rest % letters.len()]);
                rest /= letters.len();
            }
            Some(out.into_iter().rev().collect())
        }
        System::Additive(table, max) => {
            let mut rest = Some(value).filter(|v| (1..=max).contains(v))?;
            let mut out = String::new();
            for &(weight, symbol) in table {
                while rest >= weight {
                    out.push_str(symbol);
                    rest -= weight;
                }
            }
            Some(out)
        }
        System::Fixed(symbols) => {
            usize::try_from(value).ok()?.checked_sub(1).and_then(|i| symbols.chars().nth(i)).map(String::from)
        }
        System::EastAsian(rules) => east_asian(rules, value),
    }
}

fn east_asian(rules: &EastAsian, value: i32) -> Option<String> {
    let size = value.unsigned_abs();
    if size > 9999 {
        return None;
    }
    if size == 0 {
        return Some(rules.digits[0].to_string());
    }
    let mut out = String::from(if value < 0 { rules.negative } else { "" });
    let mut pending_zero = false;
    let mut started = false;
    for power in (0..4u32).rev() {
        let digit = (size / 10u32.pow(power) % 10) as usize;
        if digit == 0 {
            pending_zero = started;
            continue;
        }
        if pending_zero && rules.writes_zero {
            out.push_str(rules.digits[0]);
        }
        let silent = digit == 1
            && power > 0
            && match rules.drops_one {
                Drops::Never => false,
                Drops::Teens => size < 20,
                Drops::Always => true,
            };
        if !silent {
            out.push_str(rules.digits[digit]);
        }
        if power > 0 {
            out.push_str(rules.units[power as usize - 1]);
        }
        (started, pending_zero) = (true, false);
    }
    Some(out)
}

/// Lo que va detrás del número en una viñeta.
pub(super) fn suffix(name: &str) -> &'static str {
    match name {
        _ if name.starts_with("cjk") || name.contains("chinese") || name.contains("japanese") => "、",
        _ if name.starts_with("hiragana") || name.starts_with("katakana") => "、",
        _ if name.starts_with("korean") => ", ",
        "disc" | "circle" | "square" | "disclosure-open" | "disclosure-closed" => " ",
        _ if name.starts_with("ethiopic-numeric") => "/ ",
        _ => ". ",
    }
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn numeraciones_corrientes() {
        let all = |name: &str, values: &[i32]| values.iter().map(|v| format(name, *v)).collect::<Vec<_>>().join(" ");
        assert_eq!(all("decimal", &[0, 7, -12, i32::MIN]), "0 7 -12 -2147483648");
        assert_eq!(all("decimal-leading-zero", &[0, 7, 12, -5, 100]), "00 07 12 -05 100");
        assert_eq!(all("lower-alpha", &[1, 26, 27, 52, 53, 703]), "a z aa az ba aaa");
        assert_eq!(
            all("upper-roman", &[1, 4, 9, 14, 40, 90, 400, 1994, 3999]),
            "I IV IX XIV XL XC CD MCMXCIV MMMCMXCIX"
        );
        assert_eq!(all("lower-greek", &[1, 24, 25]), "α ω αα");
        assert_eq!(all("arabic-indic", &[10, 45]), "١٠ ٤٥");
        assert_eq!(all("hebrew", &[15, 16, 115]), "טו טז קטו");
    }

    #[test]
    fn lo_que_no_se_puede_escribir_sale_en_decimal() {
        assert_eq!(format("lower-alpha", 0), "0");
        assert_eq!(format("upper-roman", 4000), "4000");
        assert_eq!(format("lower-roman", -3), "-3");
        assert_eq!(format("cjk-earthly-branch", 13), "13");
        assert_eq!(format("inventada", 5), "5");
        assert_eq!(format("trad-chinese-formal", 10_000), "10000");
    }

    #[test]
    fn chino_japones_y_coreano() {
        assert_eq!(format("simp-chinese-informal", 11), "十一");
        assert_eq!(format("simp-chinese-informal", 110), "一百一十");
        assert_eq!(format("simp-chinese-informal", 1001), "一千零一");
        assert_eq!(format("simp-chinese-informal", 1010), "一千零一十");
        assert_eq!(format("simp-chinese-formal", 11), "壹拾壹");
        assert_eq!(format("japanese-informal", 1111), "千百十一");
        assert_eq!(format("japanese-informal", 2000), "二千");
        assert_eq!(format("korean-hangul-formal", 21), "이십일");
        assert_eq!(format("trad-chinese-informal", -5), "負五");
        assert_eq!(format("simp-chinese-informal", 0), "零");
    }
}
