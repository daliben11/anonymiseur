//! Modèle XML minimal au-dessus de quick-xml : une liste d'événements qui gardent leur plage d'octets d'origine.
//!
//! Un nœud non modifié est recopié octet pour octet. Seuls les nœuds modifiés sont réécrits.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Genre {
    Debut,
    Vide,
    Fin,
    Texte,
    Autre,
}

#[derive(Clone, Debug)]
pub(crate) struct Noeud {
    pub genre: Genre,
    /// Plage d'octets du nœud dans la source.
    pub brut: Range<usize>,
    /// Nom complet, avec son préfixe (`w:t`).
    pub nom: String,
    /// Attributs, valeurs sans échappement.
    pub attrs: Vec<(String, String)>,
    /// Texte sans échappement (nœud de texte seulement).
    pub texte: String,
    pub modifie: bool,
    pub supprime: bool,
}

/// Nom sans préfixe : `w:t` donne `t`.
pub(crate) fn local(nom: &str) -> &str {
    nom.rsplit(':').next().unwrap_or(nom)
}

/// Préfixe d'un nom : `w:t` donne `w`, `t` donne la chaîne vide.
pub(crate) fn prefixe(nom: &str) -> &str {
    match nom.rfind(':') {
        Some(p) => &nom[..p],
        None => "",
    }
}

pub(crate) fn desechapper(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut o = String::with_capacity(s.len());
    let mut reste = s;
    while let Some(p) = reste.find('&') {
        o.push_str(&reste[..p]);
        let apres = &reste[p + 1..];
        let fin = apres.find(';').filter(|f| *f <= 10);
        let rempl = fin.and_then(|f| {
            let n = &apres[..f];
            match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
                _ if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            }
        });
        match (rempl, fin) {
            (Some(c), Some(f)) => {
                o.push(c);
                reste = &apres[f + 1..];
            }
            _ => {
                o.push('&');
                reste = apres;
            }
        }
    }
    o.push_str(reste);
    o
}

pub(crate) fn echapper_texte(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn echapper_attr(s: &str) -> String {
    echapper_texte(s)
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

/// Découpe une partie XML en nœuds. Erreur si le XML est mal formé ou n'est pas en UTF-8.
pub(crate) fn analyser(src: &[u8]) -> Result<Vec<Noeud>, String> {
    if src.starts_with(&[0xFF, 0xFE]) || src.starts_with(&[0xFE, 0xFF]) {
        return Err("XML en UTF-16 : non lu".to_string());
    }
    let chaine = |b: &[u8]| std::str::from_utf8(b).map(|s| s.to_string()).map_err(|e| format!("XML non UTF-8 : {e}"));
    let mut lecteur = Reader::from_reader(src);
    let mut tampon = Vec::new();
    let mut noeuds = Vec::new();
    let mut profondeur: i64 = 0;
    loop {
        let a = lecteur.buffer_position() as usize;
        let ev = lecteur.read_event_into(&mut tampon).map_err(|e| format!("erreur XML à l'octet {a} : {e}"))?;
        let b = lecteur.buffer_position() as usize;
        let mut n = Noeud {
            genre: Genre::Autre,
            brut: a..b,
            nom: String::new(),
            attrs: vec![],
            texte: String::new(),
            modifie: false,
            supprime: false,
        };
        match &ev {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => {
                n.genre = if matches!(ev, Event::Start(_)) { Genre::Debut } else { Genre::Vide };
                n.nom = AsRef::<str>::as_ref(&e.name()).to_string();
                for at in e.attributes() {
                    let at = at.map_err(|e| format!("attribut invalide à l'octet {a} : {e}"))?;
                    n.attrs.push((AsRef::<str>::as_ref(&at.key).to_string(), desechapper(&at.value)));
                }
                if n.genre == Genre::Debut {
                    profondeur += 1;
                }
            }
            Event::End(e) => {
                n.genre = Genre::Fin;
                n.nom = AsRef::<str>::as_ref(&e.name()).to_string();
                profondeur -= 1;
                if profondeur < 0 {
                    return Err(format!("balise fermante en trop à l'octet {a}"));
                }
            }
            Event::Text(_) | Event::GeneralRef(_) => {
                n.genre = Genre::Texte;
                n.texte = desechapper(&chaine(&src[a..b])?);
            }
            Event::CData(e) => {
                n.genre = Genre::Texte;
                n.texte = AsRef::<str>::as_ref(e).to_string();
            }
            _ => {}
        }
        noeuds.push(n);
        tampon.clear();
    }
    if profondeur != 0 {
        return Err("XML tronqué : une balise n'est pas fermée".to_string());
    }
    Ok(noeuds)
}

/// Indice du nœud qui ferme l'élément ouvert à `i`. Pour un élément vide : `i`.
pub(crate) fn fin_de(noeuds: &[Noeud], i: usize) -> usize {
    if noeuds[i].genre != Genre::Debut {
        return i;
    }
    let mut prof = 0usize;
    for (j, nd) in noeuds.iter().enumerate().skip(i) {
        match nd.genre {
            Genre::Debut => prof += 1,
            Genre::Fin => {
                prof -= 1;
                if prof == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    noeuds.len() - 1
}

/// Réécrit la partie. Un nœud non modifié est recopié octet pour octet.
pub(crate) fn ecrire(noeuds: &[Noeud], src: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(src.len());
    for n in noeuds {
        if n.supprime {
            continue;
        }
        if !n.modifie {
            o.extend_from_slice(&src[n.brut.clone()]);
            continue;
        }
        match n.genre {
            Genre::Debut | Genre::Vide => {
                o.push(b'<');
                o.extend_from_slice(n.nom.as_bytes());
                for (k, v) in &n.attrs {
                    o.extend_from_slice(format!(" {}=\"{}\"", k, echapper_attr(v)).as_bytes());
                }
                o.extend_from_slice(if n.genre == Genre::Vide { b"/>" } else { b">" });
            }
            Genre::Texte => o.extend_from_slice(echapper_texte(&n.texte).as_bytes()),
            _ => o.extend_from_slice(&src[n.brut.clone()]),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_octet_pour_octet() {
        let src = "<?xml version=\"1.0\"?>\n<a x='1'  y=\"&amp;\"><!-- c --><b/>t&lt;x<![CDATA[<z>]]></a>".as_bytes();
        let n = analyser(src).unwrap();
        assert_eq!(ecrire(&n, src), src);
        assert_eq!(n[2].attrs, vec![("x".to_string(), "1".to_string()), ("y".to_string(), "&".to_string())]);
    }

    #[test]
    fn noeud_modifie_reecrit() {
        let src = b"<a><w:t>Jean &amp; fils</w:t></a>";
        let mut n = analyser(src).unwrap();
        let textes: String = n.iter().filter(|x| x.genre == Genre::Texte).map(|x| x.texte.as_str()).collect();
        assert_eq!(textes, "Jean & fils");
        let premier = n.iter().position(|x| x.genre == Genre::Texte).unwrap();
        for (i, x) in n.iter_mut().enumerate() {
            if x.genre == Genre::Texte {
                if i == premier {
                    x.texte = "[NOM_1] & <fils>".into();
                    x.modifie = true;
                } else {
                    x.supprime = true;
                }
            }
        }
        assert_eq!(String::from_utf8(ecrire(&n, src)).unwrap(), "<a><w:t>[NOM_1] &amp; &lt;fils&gt;</w:t></a>");
    }

    #[test]
    fn xml_mal_forme() {
        assert!(analyser(b"<a><b></a>").is_err());
        assert!(analyser(b"<a>").is_err());
        assert!(analyser(&[0xFF, 0xFE, b'<', 0]).is_err());
    }

    #[test]
    fn noms() {
        assert_eq!(local("w:t"), "t");
        assert_eq!(prefixe("w:t"), "w");
        assert_eq!(prefixe("t"), "");
        let n = analyser(b"<a><b><c/></b><d/></a>").unwrap();
        assert_eq!(fin_de(&n, 0), n.len() - 1);
        assert_eq!(fin_de(&n, 1), 3);
        assert_eq!(fin_de(&n, 2), 2);
    }
}
