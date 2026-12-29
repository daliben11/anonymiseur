//! Polices PDF : décodage code -> Unicode et largeur de chaque glyphe.
//!
//! Une police sans table Unicode fiable est marquée « non fiable » : la page passe alors par le
//! repli image. L'outil ne caviarde jamais un texte qu'il ne sait pas lire.

use crate::std14;
use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;

pub fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    let mut cur = o;
    for _ in 0..16 {
        match cur {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(n) => cur = n,
                Err(_) => return cur,
            },
            _ => return cur,
        }
    }
    cur
}

pub fn dico<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match deref(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

pub fn nombre(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}

pub struct Glyphe {
    pub debut: usize,
    pub len: usize,
    pub texte: Option<String>,
    pub w: f64,
    pub espace: bool,
}

pub struct Police {
    pub nom: String,
    pub type0: bool,
    tounicode: Option<HashMap<u32, String>>,
    table: Vec<Option<String>>,
    largeurs: HashMap<u32, f64>,
    defaut: f64,
    pub ascent: f64,
    pub descent: f64,
    pub fiable: bool,
    pub raison: String,
}

fn glyphe_unicode(nom: &str) -> Option<String> {
    if let Some((_, c)) = std14::GLYPHES.iter().find(|(n, _)| *n == nom) {
        return Some(c.to_string());
    }
    let base = nom.split('.').next().unwrap_or(nom);
    if base != nom {
        return glyphe_unicode(base);
    }
    let hexa = |h: &str| u32::from_str_radix(h, 16).ok().and_then(char::from_u32).map(|c| c.to_string());
    if let Some(h) = nom.strip_prefix("uni") {
        if h.len() == 4 {
            return hexa(h);
        }
    }
    if let Some(h) = nom.strip_prefix('u') {
        if (4..=6).contains(&h.len()) {
            return hexa(h);
        }
    }
    None
}

fn nom_std14(base: &str) -> Option<&'static str> {
    let b = base.split('+').last().unwrap_or(base).replace(' ', "");
    let bl = b.to_lowercase();
    let gras = bl.contains("bold");
    let ital = bl.contains("italic") || bl.contains("oblique");
    let fam = if bl.starts_with("helvetica") || bl.starts_with("arial") {
        0
    } else if bl.starts_with("times") {
        1
    } else if bl.starts_with("courier") {
        2
    } else {
        return None;
    };
    Some(match (fam, gras, ital) {
        (0, false, false) => "Helvetica",
        (0, true, false) => "Helvetica-Bold",
        (0, false, true) => "Helvetica-Oblique",
        (0, true, true) => "Helvetica-BoldOblique",
        (1, false, false) => "Times-Roman",
        (1, true, false) => "Times-Bold",
        (1, false, true) => "Times-Italic",
        (1, true, true) => "Times-BoldItalic",
        (_, false, false) => "Courier",
        (_, true, false) => "Courier-Bold",
        (_, false, true) => "Courier-Oblique",
        _ => "Courier-BoldOblique",
    })
}

/// Lit un CMap ToUnicode (bfchar et bfrange).
pub fn lire_tounicode(data: &[u8]) -> HashMap<u32, String> {
    #[derive(Debug, PartialEq)]
    enum T {
        Hex(Vec<u8>),
        Ouvre,
        Ferme,
        Mot(String),
    }
    let mut toks = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c == b'<' && data.get(i + 1) != Some(&b'<') {
            let mut j = i + 1;
            let mut h = Vec::new();
            while j < data.len() && data[j] != b'>' {
                if data[j].is_ascii_hexdigit() {
                    h.push(data[j]);
                }
                j += 1;
            }
            if h.len() % 2 == 1 {
                h.push(b'0');
            }
            let octets = h
                .chunks(2)
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap_or("0"), 16).unwrap_or(0))
                .collect();
            toks.push(T::Hex(octets));
            i = j + 1;
        } else if c == b'[' {
            toks.push(T::Ouvre);
            i += 1;
        } else if c == b']' {
            toks.push(T::Ferme);
            i += 1;
        } else if c == b'%' {
            while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
        } else if c.is_ascii_whitespace() || c == b'<' || c == b'>' {
            i += 1;
        } else {
            let mut j = i;
            while j < data.len() && !data[j].is_ascii_whitespace() && !b"<>[]".contains(&data[j]) {
                j += 1;
            }
            toks.push(T::Mot(String::from_utf8_lossy(&data[i..j]).to_string()));
            i = j;
        }
    }
    let code = |b: &[u8]| b.iter().fold(0u32, |a, x| (a << 8) | *x as u32);
    let utf16 = |b: &[u8]| {
        let u: Vec<u16> = b.chunks(2).map(|p| ((p[0] as u16) << 8) | *p.get(1).unwrap_or(&0) as u16).collect();
        String::from_utf16_lossy(&u)
    };
    let mut map = HashMap::new();
    let mut k = 0;
    while k < toks.len() {
        match &toks[k] {
            T::Mot(m) if m == "beginbfchar" => {
                k += 1;
                while k + 1 < toks.len() {
                    if let (T::Hex(a), T::Hex(b)) = (&toks[k], &toks[k + 1]) {
                        map.insert(code(a), utf16(b));
                        k += 2;
                    } else {
                        break;
                    }
                }
            }
            T::Mot(m) if m == "beginbfrange" => {
                k += 1;
                while k + 2 < toks.len() {
                    let (lo, hi) = match (&toks[k], &toks[k + 1]) {
                        (T::Hex(a), T::Hex(b)) => (code(a), code(b)),
                        _ => break,
                    };
                    match &toks[k + 2] {
                        T::Hex(d) => {
                            let mut u: Vec<u16> = d.chunks(2).map(|p| ((p[0] as u16) << 8) | *p.get(1).unwrap_or(&0) as u16).collect();
                            for c in lo..=hi.min(lo + 65535) {
                                map.insert(c, String::from_utf16_lossy(&u));
                                if let Some(l) = u.last_mut() {
                                    *l = l.wrapping_add(1);
                                }
                            }
                            k += 3;
                        }
                        T::Ouvre => {
                            k += 3;
                            let mut c = lo;
                            while k < toks.len() && toks[k] != T::Ferme {
                                if let T::Hex(d) = &toks[k] {
                                    map.insert(c, utf16(d));
                                    c += 1;
                                }
                                k += 1;
                            }
                            k += 1;
                        }
                        _ => break,
                    }
                }
            }
            _ => k += 1,
        }
    }
    map
}

impl Police {
    pub fn charger(doc: &Document, d: &Dictionary) -> Police {
        let nom_de = |k: &[u8]| {
            d.get(k)
                .ok()
                .map(|o| deref(doc, o))
                .and_then(|o| o.as_name().ok())
                .map(|n| String::from_utf8_lossy(n).to_string())
        };
        let sous_type = nom_de(b"Subtype").unwrap_or_default();
        let base = nom_de(b"BaseFont").unwrap_or_default();
        let mut p = Police {
            nom: base.clone(),
            type0: sous_type == "Type0",
            tounicode: None,
            table: vec![None; 256],
            largeurs: HashMap::new(),
            defaut: 0.0,
            ascent: 800.0,
            descent: -220.0,
            fiable: true,
            raison: String::new(),
        };
        if let Ok(tu) = d.get(b"ToUnicode") {
            if let Object::Stream(s) = deref(doc, tu) {
                let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                let m = lire_tounicode(&data);
                if !m.is_empty() {
                    p.tounicode = Some(m);
                }
            }
        }
        let douteux = |p: &mut Police, r: &str| {
            p.fiable = false;
            if p.raison.is_empty() {
                p.raison = r.to_string();
            }
        };
        if p.type0 {
            let enc = nom_de(b"Encoding").unwrap_or_default();
            if enc != "Identity-H" {
                douteux(&mut p, &format!("police composite, encodage {enc:?} non géré"));
            }
            if p.tounicode.is_none() {
                douteux(&mut p, "police composite sans ToUnicode");
            }
            p.defaut = 1000.0;
            let desc = d
                .get(b"DescendantFonts")
                .ok()
                .map(|o| deref(doc, o))
                .and_then(|o| o.as_array().ok())
                .and_then(|a| a.first())
                .and_then(|o| dico(doc, o));
            if let Some(df) = desc {
                if let Some(dw) = df.get(b"DW").ok().map(|o| deref(doc, o)).and_then(nombre) {
                    p.defaut = dw;
                }
                if let Some(w) = df.get(b"W").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
                    let mut i = 0;
                    while i < w.len() {
                        let c0 = nombre(deref(doc, &w[i])).unwrap_or(0.0) as u32;
                        match w.get(i + 1).map(|o| deref(doc, o)) {
                            Some(Object::Array(l)) => {
                                for (j, x) in l.iter().enumerate() {
                                    if let Some(v) = nombre(deref(doc, x)) {
                                        p.largeurs.insert(c0 + j as u32, v);
                                    }
                                }
                                i += 2;
                            }
                            Some(o) => {
                                let c1 = nombre(o).unwrap_or(0.0) as u32;
                                let v = w.get(i + 2).map(|o| deref(doc, o)).and_then(nombre).unwrap_or(p.defaut);
                                for c in c0..=c1.min(c0 + 65535) {
                                    p.largeurs.insert(c, v);
                                }
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
                p.lire_descripteur(doc, df);
            } else {
                douteux(&mut p, "police composite sans DescendantFonts");
            }
            return p;
        }
        // ---- police simple
        let std = nom_std14(&base);
        let mut noms: Vec<String> = vec![String::new(); 256];
        let base_connue;
        let appliquer = |noms: &mut Vec<String>, n: &str| -> bool {
            let t = match n {
                "WinAnsiEncoding" => &std14::WINANSI,
                "MacRomanEncoding" => &std14::MACROMAN,
                "StandardEncoding" => &std14::STANDARD,
                _ => return false,
            };
            for (i, g) in t.iter().enumerate() {
                noms[i] = g.to_string();
            }
            true
        };
        match d.get(b"Encoding").ok().map(|o| deref(doc, o)) {
            Some(Object::Name(n)) => {
                base_connue = appliquer(&mut noms, &String::from_utf8_lossy(n));
            }
            Some(Object::Dictionary(e)) => {
                let b = e
                    .get(b"BaseEncoding")
                    .ok()
                    .map(|o| deref(doc, o))
                    .and_then(|o| o.as_name().ok())
                    .map(|n| String::from_utf8_lossy(n).to_string());
                base_connue = match b {
                    Some(b) => appliquer(&mut noms, &b),
                    None => appliquer(&mut noms, "StandardEncoding") && std.is_some(),
                };
                if let Some(diff) = e.get(b"Differences").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
                    let mut c = 0usize;
                    for x in diff {
                        match deref(doc, x) {
                            Object::Name(n) => {
                                if c < 256 {
                                    noms[c] = String::from_utf8_lossy(n).to_string();
                                }
                                c += 1;
                            }
                            o => c = nombre(o).unwrap_or(0.0) as usize,
                        }
                    }
                }
            }
            _ => {
                base_connue = appliquer(&mut noms, "StandardEncoding") && std.is_some();
            }
        }
        for (i, n) in noms.iter().enumerate() {
            if !n.is_empty() {
                p.table[i] = glyphe_unicode(n);
            }
        }
        if !base_connue && p.tounicode.is_none() {
            douteux(&mut p, "police simple sans encodage connu ni ToUnicode");
        }
        if sous_type == "Type3" {
            douteux(&mut p, "police Type3 (largeurs en espace glyphe)");
        }
        // largeurs
        let premier = d.get(b"FirstChar").ok().map(|o| deref(doc, o)).and_then(nombre).unwrap_or(0.0) as u32;
        let mut a_largeurs = false;
        if let Some(w) = d.get(b"Widths").ok().map(|o| deref(doc, o)).and_then(|o| o.as_array().ok()) {
            for (j, x) in w.iter().enumerate() {
                if let Some(v) = nombre(deref(doc, x)) {
                    p.largeurs.insert(premier + j as u32, v);
                    a_largeurs = true;
                }
            }
        }
        if let Some(fd) = d.get(b"FontDescriptor").ok().and_then(|o| dico(doc, o)) {
            if let Some(m) = fd.get(b"MissingWidth").ok().map(|o| deref(doc, o)).and_then(nombre) {
                p.defaut = m;
            }
        }
        p.lire_descripteur(doc, d);
        if !a_largeurs {
            match std.and_then(|s| std14::POLICES.iter().find(|(n, ..)| *n == s)) {
                Some((_, asc, desc, l)) => {
                    p.ascent = *asc as f64;
                    p.descent = *desc as f64;
                    for (i, n) in noms.iter().enumerate() {
                        if let Some((_, w)) = l.iter().find(|(g, _)| g == n) {
                            p.largeurs.insert(i as u32, *w as f64);
                        }
                    }
                }
                None => douteux(&mut p, "police simple sans /Widths, hors des 14 polices standard"),
            }
        }
        p
    }

    fn lire_descripteur(&mut self, doc: &Document, d: &Dictionary) {
        if let Some(fd) = d.get(b"FontDescriptor").ok().and_then(|o| dico(doc, o)) {
            let a = fd.get(b"Ascent").ok().map(|o| deref(doc, o)).and_then(nombre);
            let de = fd.get(b"Descent").ok().map(|o| deref(doc, o)).and_then(nombre);
            if let (Some(a), Some(de)) = (a, de) {
                if a > 300.0 && a < 1500.0 && de <= 0.0 && de > -800.0 {
                    self.ascent = a;
                    self.descent = de.min(-150.0);
                }
            }
        }
    }

    pub fn decoder(&self, octets: &[u8]) -> Vec<Glyphe> {
        let mut out = Vec::new();
        if self.type0 {
            let mut i = 0;
            while i + 1 < octets.len() {
                let code = ((octets[i] as u32) << 8) | octets[i + 1] as u32;
                let texte = self.tounicode.as_ref().and_then(|m| m.get(&code)).cloned();
                let w = self.largeurs.get(&code).copied().unwrap_or(self.defaut);
                out.push(Glyphe {
                    debut: i,
                    len: 2,
                    texte,
                    w,
                    espace: false,
                });
                i += 2;
            }
            if i < octets.len() {
                out.push(Glyphe {
                    debut: i,
                    len: 1,
                    texte: None,
                    w: 0.0,
                    espace: false,
                });
            }
        } else {
            for (i, b) in octets.iter().enumerate() {
                let code = *b as u32;
                let texte = self
                    .tounicode
                    .as_ref()
                    .and_then(|m| m.get(&code))
                    .cloned()
                    .or_else(|| self.table[*b as usize].clone());
                let w = self.largeurs.get(&code).copied().unwrap_or(self.defaut);
                out.push(Glyphe {
                    debut: i,
                    len: 1,
                    texte,
                    w,
                    espace: *b == 32,
                });
            }
        }
        out
    }
}
