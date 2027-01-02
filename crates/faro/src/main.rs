//! Faro, un navegador web escrito desde cero.

mod capture;
mod downloads;
mod interface;
mod pages;
mod profile;
mod rehearsal;
mod shell;
mod tab;
mod text;

use std::path::PathBuf;
use std::process::ExitCode;

#[global_allocator]
static MEMORY: faro_window::Memory = faro_window::Memory;

const HELP: &str = "\
Faro, un navegador web escrito desde cero.

  faro [página…]                      abre el navegador; cada página es una dirección, un archivo o algo que buscar
  faro captura <página> <salida.png>  la guarda en una imagen
  faro texto <página>                 escribe lo que se lee en ella
  faro dom <página>                   escribe su HTML después de ejecutar los guiones
  faro js <página> <código>           ejecuta JavaScript en ella y escribe el resultado

Opciones:
  --perfil <carpeta>   dónde se guardan el historial, los marcadores y las cookies
  --privado            no guarda nada
  --ancho <px>         ancho de la ventana al capturar (1280)
  --alto <px>          alto de la ventana al capturar (800)
  --escala <n>         píxeles de la imagen por cada píxel de la página (1)
  --espera <ms>        cuánto se espera después de cargar (500)
  --entera             captura la página entera, y no solo lo que cabe en la ventana
  --oscuro             pide a la página sus colores oscuros
  --con-anuncios       no bloquea anuncios ni rastreadores al capturar, ni en las demás órdenes sin ventana
  -h, --ayuda          enseña esto
  -V, --version        enseña la versión
";

/// Lo que se ha pedido en la línea de órdenes.
#[derive(Default)]
pub(crate) struct Arguments {
    /// La orden y lo que lleva, o las páginas que hay que abrir.
    pub words: Vec<String>,
    pub profile: Option<PathBuf>,
    pub is_private: bool,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub scale: Option<f32>,
    pub wait: Option<u64>,
    pub is_whole: bool,
    pub is_dark: bool,
    pub has_ads: bool,
    /// Un guion que maneja la ventana. No sale en la ayuda: es para las pruebas.
    pub rehearsal: Option<PathBuf>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Option<Arguments>, String> {
    let mut out = Arguments::default();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("falta el valor de {arg}"));
        let number = |text: String| match text.parse::<f32>() {
            Ok(n) if n > 0.0 && n <= 32_768.0 => Ok(Some(n)),
            _ => Err(format!("«{text}» no vale para {arg}")),
        };
        match arg.as_str() {
            "-h" | "--ayuda" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("faro {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--perfil" => out.profile = Some(value()?.into()),
            "--ensayo" => out.rehearsal = Some(value()?.into()),
            "--privado" => out.is_private = true,
            "--entera" => out.is_whole = true,
            "--oscuro" => out.is_dark = true,
            "--con-anuncios" => out.has_ads = true,
            "--ancho" => out.width = number(value()?)?,
            "--alto" => out.height = number(value()?)?,
            "--escala" => out.scale = number(value()?)?,
            "--espera" => {
                let text = value()?;
                out.wait = Some(text.parse().map_err(|_| format!("«{text}» no vale para {arg}"))?);
            }
            // Lo que pone macOS al abrir un programa desde el Finder.
            other if other.starts_with("-psn_") => {}
            other if other.starts_with("--") => return Err(format!("no existe la opción {other}; prueba con --ayuda")),
            _ => out.words.push(arg),
        }
    }
    Ok(Some(out))
}

fn main() -> ExitCode {
    faro_base::lifespan::connect(faro_window::mark_short_lived);
    let done = match parse(std::env::args().skip(1)) {
        Ok(None) => Ok(()),
        Ok(Some(args)) => match args.words.first().map(String::as_str) {
            Some("captura" | "texto" | "dom" | "js") => capture::run(&args),
            _ => shell::run(args),
        },
        Err(error) => Err(error),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("faro: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Option<Arguments>, String> {
        parse(line.split(' ').map(str::to_owned))
    }

    #[test]
    fn se_entienden_las_opciones() {
        let args = read("captura a.html b.png --ancho 640 --entera --espera 20 --con-anuncios")
            .ok()
            .flatten()
            .expect("está bien");
        assert_eq!(args.words, ["captura", "a.html", "b.png"]);
        assert_eq!((args.width, args.is_whole, args.wait, args.has_ads), (Some(640.0), true, Some(20), true));
    }

    #[test]
    fn se_explica_lo_que_esta_mal() {
        let error = |line| read(line).err().expect("está mal");
        assert_eq!(error("--ancho"), "falta el valor de --ancho");
        assert_eq!(error("--ancho -3"), "«-3» no vale para --ancho");
        assert!(error("--raro").starts_with("no existe la opción --raro"));
    }
}
