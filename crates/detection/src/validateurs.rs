//! Validateurs des identifiants à clé. Rust pur, sans dépendance.
//!
//! Chaque règle cite sa source. Trois règles étaient écrites de mémoire dans le prototype.
//! Elles ont été relues le 2026-12-28 sur une source secondaire (Wikipédia). Voir chaque fonction.

/// Garde les chiffres d'une chaîne.
pub fn chiffres(s: &str) -> Vec<u8> {
    s.bytes().filter(|b| b.is_ascii_digit()).map(|b| b - b'0').collect()
}

/// Formule de Luhn : en partant de la droite, un chiffre sur deux est doublé.
pub fn luhn(ch: &[u8]) -> bool {
    if ch.is_empty() {
        return false;
    }
    let mut somme = 0u32;
    for (i, &c) in ch.iter().rev().enumerate() {
        let mut v = c as u32;
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        somme += v;
    }
    somme % 10 == 0
}

/// NIR : 13 caractères et une clé de 2 chiffres. Clé = 97 − (nombre de 13 chiffres mod 97).
///
/// Corse : 2A est remplacé par 19 et 2B par 18 avant le calcul.
/// Source relue : fr.wikipedia.org, « Numéro de sécurité sociale en France », note sur la clé :
/// « On peut aussi, plus simplement, remplacer 2A par 19 et 2B par 18. »
/// L'article ne cite pas de texte officiel pour cette note : la règle reste à confirmer sur une source de l'Insee.
pub fn nir_valide(nir: &str) -> bool {
    let compact: String = nir.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    if compact.len() != 15 {
        return false;
    }
    let (corps, cle) = compact.split_at(13);
    let corps = match &corps[5..7] {
        "2A" => format!("{}19{}", &corps[..5], &corps[7..]),
        "2B" => format!("{}18{}", &corps[..5], &corps[7..]),
        _ => corps.to_string(),
    };
    match (corps.parse::<u64>(), cle.parse::<u64>()) {
        (Ok(n), Ok(k)) => 97 - (n % 97) == k,
        _ => false,
    }
}

/// SIREN : 9 chiffres, formule de Luhn.
pub fn siren_valide(s: &str) -> bool {
    let c = chiffres(s);
    c.len() == 9 && luhn(&c)
}

/// SIREN de La Poste. Ses établissements ne suivent pas la formule de Luhn.
const SIREN_LA_POSTE: [u8; 9] = [3, 5, 6, 0, 0, 0, 0, 0, 0];

/// SIRET : 14 chiffres, formule de Luhn.
///
/// Exception : pour un établissement de La Poste (SIREN 356 000 000), la somme des 14 chiffres
/// est un multiple de 5. Le siège (356 000 000 00048) suit la formule de Luhn.
/// Source relue : fr.wikipedia.org, « Système d'identification du répertoire des établissements »,
/// qui cite la lettre d'information Sirene n° 16 de l'Insee (novembre 2013).
/// La lettre de l'Insee elle-même n'a pas été lue.
pub fn siret_valide(s: &str) -> bool {
    let c = chiffres(s);
    if c.len() != 14 {
        return false;
    }
    if luhn(&c) {
        return true;
    }
    c[..9] == SIREN_LA_POSTE && c.iter().map(|&x| x as u32).sum::<u32>() % 5 == 0
}

/// TVA intracommunautaire française à clé numérique : clé = (12 + 3 × (SIREN mod 97)) mod 97.
pub fn tva_fr_valide(s: &str) -> bool {
    let compact: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    if compact.len() != 13 || !compact.starts_with("FR") {
        return false;
    }
    match (compact[2..4].parse::<u64>(), compact[4..].parse::<u64>()) {
        (Ok(cle), Ok(siren)) => (12 + 3 * (siren % 97)) % 97 == cle,
        _ => false,
    }
}

/// Longueur de l'IBAN par pays, pour 34 pays (zone SEPA et voisins).
///
/// Source relue : en.wikipedia.org, « International Bank Account Number », table des formats par pays,
/// qui cite le registre IBAN de SWIFT (version 99, décembre 2024). Les 34 longueurs concordent.
/// Le registre SWIFT lui-même n'a pas été lu. Un pays absent de cette table n'a pas de longueur connue ici.
pub fn longueur_iban(pays: &str) -> Option<usize> {
    Some(match pays {
        "NO" => 15,
        "BE" => 16,
        "NL" | "DK" | "FI" => 18,
        "SI" => 19,
        "LU" | "AT" | "EE" | "LT" => 20,
        "CH" | "LI" | "HR" | "LV" => 21,
        "DE" | "GB" | "IE" | "BG" => 22,
        "ES" | "SE" | "CZ" | "SK" | "RO" => 24,
        "PT" => 25,
        "IS" => 26,
        "FR" | "MC" | "IT" | "SM" | "GR" => 27,
        "PL" | "HU" | "CY" => 28,
        "MT" => 31,
        _ => return None,
    })
}

/// IBAN : reste 1 modulo 97 après le déplacement des 4 premiers caractères à la fin (ISO 13616).
/// Si le pays est dans la table [`longueur_iban`], la longueur doit être la sienne.
/// Sinon, la longueur doit être entre 15 et 34.
pub fn iban_valide(s: &str) -> bool {
    let c: Vec<char> = s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    if c.len() < 15 || c.len() > 34 {
        return false;
    }
    if !(c[0].is_ascii_uppercase() && c[1].is_ascii_uppercase() && c[2].is_ascii_digit() && c[3].is_ascii_digit()) {
        return false;
    }
    let pays: String = c[..2].iter().collect();
    if longueur_iban(&pays).is_some_and(|l| l != c.len()) {
        return false;
    }
    let mut reste = 0u32;
    for &ch in c[4..].iter().chain(c[..4].iter()) {
        let v = match ch {
            '0'..='9' => ch as u32 - '0' as u32,
            'A'..='Z' => ch as u32 - 'A' as u32 + 10,
            _ => return false,
        };
        reste = if v < 10 { (reste * 10 + v) % 97 } else { (reste * 100 + v) % 97 };
    }
    reste == 1
}

/// RPPS : 11 chiffres, formule de Luhn.
pub fn rpps_valide(s: &str) -> bool {
    let c = chiffres(s);
    c.len() == 11 && luhn(&c)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tous les numéros de ces tests sont inventés. Leur clé est calculée pour l'essai.

    #[test]
    fn nir_cle_valide() {
        assert!(nir_valide("276053306311850"));
        assert!(nir_valide("2 76 05 33 063 118 50"));
        assert!(nir_valide("1 59 08 75 056 204 68"));
        assert!(nir_valide("1.93.02.14.118.027.16"));
    }

    #[test]
    fn nir_corse() {
        assert!(nir_valide("1 74 03 2A 004 088 16"));
        assert!(nir_valide("282112B03345148"));
        assert!(nir_valide("1 74 03 2a 004 088 16"));
        assert!(!nir_valide("1 74 03 2A 004 088 15")); // clé fausse
        assert!(!nir_valide("1 74 03 2B 004 088 16")); // la clé de 2A ne vaut pas pour 2B
    }

    /// Les deux méthodes de la source donnent la même clé : remplacer 2A par 19 (2B par 18),
    /// ou mettre un zéro à la place de la lettre et soustraire 1 000 000 (2 000 000).
    #[test]
    fn nir_corse_les_deux_methodes_concordent() {
        for (corps, lettre) in [("174032A004088", 'A'), ("282112B033451", 'B'), ("160032A111222", 'A'), ("275122B999001", 'B')] {
            let zero: u64 = corps.replace(lettre, "0").parse().unwrap();
            let retrait = if lettre == 'A' { 1_000_000 } else { 2_000_000 };
            let cle = 97 - ((zero - retrait) % 97);
            assert!(nir_valide(&format!("{corps}{cle:02}")), "{corps}");
        }
    }

    #[test]
    fn nir_invalide() {
        assert!(!nir_valide("276053306311851")); // clé fausse
        assert!(!nir_valide("2760533063118")); // sans clé
        assert!(!nir_valide("27605330631185000")); // trop long
        assert!(!nir_valide("2760533O6311850")); // lettre O
    }

    #[test]
    fn siren_siret_luhn() {
        assert!(siren_valide("402 519 375"));
        assert!(siren_valide("552076143"));
        assert!(!siren_valide("123456789"));
        assert!(!siren_valide("40251937"));
        assert!(siret_valide("402 519 375 00016"));
        assert!(siret_valide("55207614300015"));
        assert!(!siret_valide("55207614300016"));
        assert!(!siret_valide("5520761430001"));
    }

    #[test]
    fn siret_la_poste() {
        assert!(siret_valide("35600000000048")); // siège : Luhn
        assert!(luhn(&chiffres("35600000000048")));
        assert!(siret_valide("35600000010000")); // établissement : somme 15, Luhn faux
        assert!(!luhn(&chiffres("35600000010000")));
        assert!(siret_valide("356 000 000 00015")); // somme 20
        assert!(!siret_valide("35600000000016")); // somme 21, Luhn faux
        assert!(!siret_valide("35600000100014")); // autre SIREN : pas d'exception
    }

    #[test]
    fn tva_fr() {
        assert!(tva_fr_valide("FR93402519375"));
        assert!(tva_fr_valide("FR01 552 076 143"));
        assert!(!tva_fr_valide("FR94402519375"));
        assert!(!tva_fr_valide("DE93402519375"));
    }

    #[test]
    fn iban() {
        assert!(iban_valide("FR16 3000 4008 1900 0123 4567 892"));
        assert!(iban_valide("FR1420041010050500013M02606")); // exemple du registre, avec une lettre
        assert!(iban_valide("DE89370400440532013000"));
        assert!(iban_valide("GB82WEST12345698765432"));
        assert!(iban_valide("BE68539007547034"));
        assert!(iban_valide("NO9386011117947"));
        assert!(iban_valide("MT84MALT011000012345MTLCAST001S"));
        assert!(!iban_valide("FR1630004008190001234567893")); // clé fausse
        assert!(!iban_valide("FR163000400819000123456789")); // trop court pour la France
        assert!(!iban_valide("1234 5678 9012 3456 7890")); // pas de code pays
    }

    #[test]
    fn longueurs_iban_de_la_table() {
        // exemples publics, de la même page que la table
        for (iban, n) in [("DE89370400440532013000", 22), ("BE68539007547034", 16), ("NO9386011117947", 15), ("MT84MALT011000012345MTLCAST001S", 31)] {
            assert_eq!(longueur_iban(&iban[..2]), Some(n));
            assert_eq!(iban.len(), n);
        }
        assert_eq!(longueur_iban("FR"), Some(27));
        assert_eq!(longueur_iban("ZZ"), None);
    }

    #[test]
    fn rpps() {
        assert!(rpps_valide("10104578231"));
        assert!(!rpps_valide("10104578232"));
        assert!(!rpps_valide("1010457823"));
    }
}
