//! Startoptionen als Text und als Liste; Werte mit Leerzeichen stehen in Anfuehrungszeichen.

/// Text wie in der Eingabeaufforderung in Argumente zerlegen
pub fn teilen(text: &str) -> Vec<String> {
    let mut aus = Vec::new();
    let mut teil = String::new();
    let (mut zitat, mut offen) = (false, false);
    for c in text.chars() {
        match c {
            '"' => {
                zitat = !zitat;
                offen = true;
            }
            c if c.is_whitespace() && !zitat => {
                if offen {
                    aus.push(std::mem::take(&mut teil));
                    offen = false;
                }
            }
            c => {
                teil.push(c);
                offen = true;
            }
        }
    }
    if offen {
        aus.push(teil);
    }
    aus
}

pub fn text(argumente: &[String]) -> String {
    let noetig = |a: &str| a.is_empty() || a.contains(|c: char| c.is_whitespace() || c == '"');
    // Anfuehrungszeichen im Wert (JSON) so, wie Windows-Programme sie lesen; davor stehende \ verdoppeln sich
    let maskiert = |a: &str| a.replace("\\\"", "\\\\\"").replace('"', "\\\"");
    let zitieren = |a: &String| if noetig(a) { format!("\"{}\"", maskiert(a)) } else { a.clone() };
    argumente.iter().map(zitieren).collect::<Vec<_>>().join(" ")
}

pub fn hat(argumente: &[String], name: &str) -> bool {
    argumente.iter().any(|a| a == name || a.strip_prefix(name).is_some_and(|r| r.starts_with('=')))
}

/// Wert einer Option: „--name wert“ oder „--name=wert“
pub fn wert<'a>(argumente: &'a [String], name: &str) -> Option<&'a str> {
    argumente.iter().enumerate().find_map(|(i, a)| {
        if a == name {
            return argumente.get(i + 1).map(String::as_str).filter(|w| !w.starts_with("--"));
        }
        a.strip_prefix(name)?.strip_prefix('=')
    })
}

/// Option ohne Wert ein- oder ausschalten
pub fn schalten(argumente: &mut Vec<String>, name: &str, an: bool) {
    argumente.retain(|a| a != name);
    if an {
        argumente.push(name.into());
    }
}

/// Option mit Wert setzen; None entfernt sie
pub fn wert_setzen(argumente: &mut Vec<String>, name: &str, neu: Option<&str>) {
    while let Some(i) = argumente.iter().position(|a| a == name || a.strip_prefix(name).is_some_and(|r| r.starts_with('='))) {
        let mit_wert = argumente[i] == name && argumente.get(i + 1).is_some_and(|w| !w.starts_with("--"));
        argumente.drain(i..=i + usize::from(mit_wert));
    }
    if let Some(w) = neu {
        argumente.extend([name.into(), w.into()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_und_liste() {
        let t = r#"-s ComfyUI\main.py --models-directory "D:\meine modelle" --cpu"#;
        let a = teilen(t);
        assert_eq!(a, ["-s", r"ComfyUI\main.py", "--models-directory", r"D:\meine modelle", "--cpu"]);
        assert_eq!(text(&a), t);
        assert!(teilen("   ").is_empty());
    }

    #[test]
    fn optionen_aendern() {
        let mut a = teilen("-s main.py --reserve-vram 2 --cpu --port=8189");
        assert_eq!(wert(&a, "--reserve-vram"), Some("2"));
        assert_eq!(wert(&a, "--port"), Some("8189"));
        assert!(hat(&a, "--port") && !hat(&a, "--po"));
        wert_setzen(&mut a, "--reserve-vram", Some("3.5"));
        schalten(&mut a, "--cpu", false);
        assert_eq!(text(&a), "-s main.py --port=8189 --reserve-vram 3.5");
        wert_setzen(&mut a, "--reserve-vram", None);
        wert_setzen(&mut a, "--port", None);
        assert_eq!(text(&a), "-s main.py");
    }
}
