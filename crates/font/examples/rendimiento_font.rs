//! Cuánto se tarda en mirar las fuentes del equipo y en componer texto.
//!
//! ```text
//! cargo run --release -p faro-font --example rendimiento_font
//! cargo run --release -p faro-font --example rendimiento_font -- "Times" 50
//! ```
//!
//! Con una familia y un número compone solo con ella esas veces, que es lo que le viene bien a un perfilador.

use std::time::{Duration, Instant};

use faro_font::{Direction, Family, FontContext, FontRequest, GenericFamily};

fn main() {
    let start = Instant::now();
    let fonts = FontContext::system();
    println!("catálogo del equipo: {:?}", start.elapsed());

    let mut arguments = std::env::args().skip(1);
    if let Some(family) = arguments.next() {
        let times: u32 = arguments.next().and_then(|n| n.parse().ok()).unwrap_or(1);
        let (paragraphs, request) = (paragraphs(LATIN), FontRequest::new(named(&family), 16.0));
        let total: Duration = (0..times).map(|_| compose(&fonts, &request, &paragraphs, Direction::LeftToRight)).sum();
        println!("{family}: 100 KB en {:?} de media", total / times);
        return;
    }

    let sentences: [(&str, Family, &str); 6] = [
        ("Arial", named("Arial"), LATIN),
        ("Times", Family::Generic(GenericFamily::Serif), LATIN),
        ("system-ui", Family::Generic(GenericFamily::SystemUi), LATIN),
        ("Hoefler Text", named("Hoefler Text"), LATIN),
        ("árabe", named("Geeza Pro"), ARABIC),
        ("japonés", named("Hiragino Sans"), JAPANESE),
    ];
    for (name, family, sentence) in sentences {
        let paragraphs = paragraphs(sentence);
        let request = FontRequest::new(family, 16.0);
        let direction = if sentence == ARABIC { Direction::RightToLeft } else { Direction::LeftToRight };
        let first = compose(&fonts, &request, &paragraphs, direction);
        let second = compose(&fonts, &request, &paragraphs, direction);
        println!("{name}: 100 KB la primera vez en {first:?}, y otra vez en {second:?}");
    }
}

fn named(name: &str) -> Family {
    Family::Named(name.into())
}

fn compose(fonts: &FontContext, request: &FontRequest, paragraphs: &[String], direction: Direction) -> Duration {
    let start = Instant::now();
    let mut glyphs = 0;
    for text in paragraphs {
        glyphs +=
            fonts.shape(request, text, 0..text.len(), direction).iter().map(|run| run.glyphs.len()).sum::<usize>();
    }
    assert!(glyphs > 0);
    start.elapsed()
}

/// Cien kilobytes en párrafos de unas trescientas letras. Las palabras cambian un poco de uno a otro para que no salgan
/// todas repetidas.
fn paragraphs(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split(' ').collect();
    let mut paragraphs = vec![String::new()];
    let mut total = 0;
    let mut state = 12345u32;
    while total < 100_000 {
        // Un generador congruente basta para barajar.
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let word = words[(state >> 16) as usize % words.len()];
        let mut text = word.to_owned();
        if state >> 8 & 3 == 0 {
            // Otra terminación de la misma escritura.
            let letters: Vec<char> = sentence.chars().filter(|c| c.is_alphabetic()).collect();
            text.push(letters[(state >> 10) as usize % letters.len()]);
        }
        total += text.len() + 1;
        let last = paragraphs.last_mut().expect("siempre hay uno");
        if !last.is_empty() {
            last.push(' ');
        }
        last.push_str(&text);
        if last.len() > 300 {
            paragraphs.push(String::new());
        }
    }
    paragraphs
}

const LATIN: &str = "En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo de los de lanza en \
                     astillero, adarga antigua, rocín flaco y galgo corredor. Una olla de algo más vaca que carnero, salpicón las más \
                     noches, duelos y quebrantos los sábados, lentejas los viernes, algún palomino de añadidura los domingos, consumían \
                     las tres partes de su hacienda. El resto della concluían sayo de velarte, calzas de velludo para las fiestas con sus \
                     pantuflos de lo mismo, los días de entre semana se honraba con su vellori de lo más fino. Tenía en su casa una ama \
                     que pasaba de los cuarenta, y una sobrina que no llegaba a los veinte, y un mozo de campo y plaza, que así ensillaba \
                     el rocín como tomaba la podadera. Frisaba la edad de nuestro hidalgo con los cincuenta años, era de complexión \
                     recia, seco de carnes, enjuto de rostro; gran madrugador y amigo de la caza.";
const ARABIC: &str =
    "يولد جميع الناس أحرارا متساوين في الكرامة والحقوق وقد وهبوا عقلا وضميرا وعليهم أن يعامل بعضهم بعضا بروح الإخاء";
const JAPANESE: &str = "すべての人間は、 生まれながらにして 自由であり、 かつ、 尊厳と 権利とについて 平等である。 人間は、 理性と良心とを 授けられており、";
