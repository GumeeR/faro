//! Cómo se carga un documento, en lo que no se puede comparar sin red.

mod comun;

use std::rc::Rc;

use comun::*;

#[test]
fn quien_no_puede_escribir_en_el_documento_avisa() {
    spacious(|| {
        let web = Rc::new(Web::default());
        web.put("https://a.test/dir/tarde.js", "", "document.write('<b id=b>x</b>')");
        let mut page =
            open(&web, "<p id=p>a</p><script async src=tarde.js></script><script defer src=tarde.js></script>");
        run(&mut page, 50);
        check(
            &mut page,
            &[(
                "[!!document.getElementById('p'), !!document.getElementById('b'), document.readyState].join()",
                "true,false,complete",
            )],
        );
        let lines = page.take_console().into_iter().map(|line| format!("{:?} {}", line.level, line.text));
        let why = "Warn Failed to execute 'write' on 'Document': It isn't possible to write into a document from an asynchronously-loaded external script unless it is explicitly opened.";
        assert_eq!(lines.collect::<Vec<_>>(), [why, why]);
    });
}

#[test]
fn la_pagina_que_dice_que_se_va_sola() {
    spacious(|| {
        let web = Rc::new(Web::default());
        let meta = |content: &str| format!("<meta http-equiv=Refresh content=\"{content}\">");
        let goes = |html: &str, after: u64| {
            let mut page = open(&web, html);
            run(&mut page, after);
            page.take_navigation().map(|to| (to.url, to.replaces))
        };
        let other = Some(("https://a.test/dir/otra.html".to_owned(), true));
        assert_eq!(goes(&meta("0;url=otra.html"), 50), other);
        assert_eq!(goes(&(meta("0;url=otra.html") + &meta("0;url=mal.html")), 50), other);
        assert_eq!(goes(&meta("0"), 50), Some(("https://a.test/dir/pagina.html".to_owned(), true)));
        // Cuando toca, y no antes.
        assert_eq!(goes(&meta("2;url=otra.html"), 1000), None);
        assert_eq!(goes(&meta("2;url=otra.html"), 2500), other);
        let late = "<script>onload = () => setTimeout(() => { const m = document.createElement('meta'); m.httpEquiv = 'refresh'; document.head.append(m); m.content = '0;url=otra.html'; }, 10)</script>";
        assert_eq!(goes(late, 200), other);
        for no in [
            format!("<noscript>{}</noscript>", meta("0;url=otra.html")),
            format!("<template>{}</template>", meta("0;url=otra.html")),
            meta("0;url=javascript:alert(1)"),
            meta("pronto;url=otra.html"),
            format!("<script>new DOMParser().parseFromString(`{}`, 'text/html')</script>", meta("0;url=otra.html")),
        ] {
            assert_eq!(goes(&no, 200), None, "{no}");
        }
        // En un marco se va el marco.
        web.put("https://a.test/dir/marco.html", "", &meta("0;url=otra.html"));
        web.put("https://a.test/dir/otra.html", "", "<body>otra");
        let mut page = open(
            &web,
            "<iframe id=f src=marco.html></iframe><iframe id=g src=marco.html sandbox=allow-same-origin></iframe>",
        );
        run(&mut page, 300);
        assert!(page.take_navigation().is_none());
        check(
            &mut page,
            &[(
                "[f, g].map((f) => f.contentDocument.body.textContent + f.contentWindow.location.pathname).join()",
                "otra/dir/otra.html,/dir/marco.html",
            )],
        );
    });
}

/// El `load` de la ventana va detrás del de lo último que llega, y de lo que se pida al oírlo.
#[test]
fn la_ventana_avisa_la_ultima() {
    spacious(|| {
        let more = "const i = new Image(); i.onload = () => said.push(2); i.src = `otra.png`";
        for (last, expected) in [
            ("<img src=a.png onload='said.push(1)'>".to_owned(), "1,ventana"),
            ("<img src=nada.png onerror='said.push(1)'>".to_owned(), "1,ventana"),
            ("<link rel=stylesheet href=h.css onload='said.push(1)'>".to_owned(), "1,ventana"),
            (format!("<img src=a.png onload='said.push(1); {more}'>"), "1,2,ventana"),
        ] {
            let web = Rc::new(Web::default());
            for name in ["a", "otra"] {
                web.put_bytes(&format!("https://a.test/dir/{name}.png"), include_bytes!("capturas/blob.png").to_vec());
            }
            web.put("https://a.test/dir/h.css", "", "p { color: red }");
            web.is_slow.set(true);
            let html = format!("<script>said = []; onload = () => said.push('ventana')</script>{last}");
            let mut page = open(&web, &html);
            web.catch_up();
            run(&mut page, 50);
            check(&mut page, &[("said.join()", expected)]);
        }
    });
}
