//! Règles des pseudos : validation de la forme et normalisation.
//!
//! La forme normalisée sert à détecter les pseudos « sosies » (« Al1ce »,
//! « alice », « ALICE », « аlice » avec un а cyrillique) : deux pseudos de
//! même forme normalisée sont considérés comme identiques. C'est cette forme
//! qui sera réservée dans le DHT.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

pub const MIN_LEN: usize = 3;
pub const MAX_LEN: usize = 24;

const SEPARATORS: [char; 3] = ['_', '-', '.'];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PseudoError {
    #[error("Le pseudo doit contenir entre {MIN_LEN} et {MAX_LEN} caractères.")]
    Length,
    #[error("Le pseudo ne peut contenir que des lettres, des chiffres et les signes _ - .")]
    Characters,
    #[error("Le pseudo doit commencer et finir par une lettre ou un chiffre.")]
    Edges,
    #[error("Le pseudo doit contenir au moins une lettre.")]
    NoLetter,
}

/// Vérifie qu'un pseudo respecte les règles d'affichage.
pub fn validate(pseudo: &str) -> Result<(), PseudoError> {
    let count = pseudo.chars().count();
    if !(MIN_LEN..=MAX_LEN).contains(&count) {
        return Err(PseudoError::Length);
    }
    if !pseudo
        .chars()
        .all(|c| c.is_alphanumeric() || SEPARATORS.contains(&c))
    {
        return Err(PseudoError::Characters);
    }
    let edge_ok = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    if !edge_ok(pseudo.chars().next()) || !edge_ok(pseudo.chars().last()) {
        return Err(PseudoError::Edges);
    }
    if !pseudo.chars().any(char::is_alphabetic) {
        return Err(PseudoError::NoLetter);
    }
    Ok(())
}

/// Forme de comparaison : minuscules, sans accents, sans séparateurs, sosies
/// ramenés à une seule lettre.
pub fn normalize(pseudo: &str) -> String {
    pseudo
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .filter(|c| !SEPARATORS.contains(c))
        .map(fold_lookalike)
        .collect()
}

/// Ramène les caractères qui se ressemblent à l'écran à un représentant.
fn fold_lookalike(c: char) -> char {
    match c {
        '0' | 'о' | 'ο' => 'o',
        '1' | 'i' | 'í' | 'ı' | '|' | 'і' | 'ӏ' => 'l',
        '3' | 'е' | 'ε' => 'e',
        '4' | 'а' | 'α' => 'a',
        '5' | 'ѕ' => 's',
        '7' => 't',
        '8' => 'b',
        'р' | 'ρ' => 'p',
        'с' | 'ϲ' => 'c',
        'х' | 'χ' => 'x',
        'у' => 'y',
        'к' | 'κ' => 'k',
        'м' => 'm',
        'н' | 'η' => 'n',
        'т' | 'τ' => 't',
        'в' | 'β' => 'b',
        'ν' => 'v',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_pseudos() {
        for p in ["alice", "Al_ice", "élodie.42", "a-b"] {
            assert_eq!(validate(p), Ok(()), "{p}");
        }
    }

    #[test]
    fn refuses_invalid_pseudos() {
        assert_eq!(validate("ab"), Err(PseudoError::Length));
        assert_eq!(validate(&"a".repeat(25)), Err(PseudoError::Length));
        assert_eq!(validate("dam ien"), Err(PseudoError::Characters));
        assert_eq!(validate("<script>"), Err(PseudoError::Characters));
        assert_eq!(validate("_alice"), Err(PseudoError::Edges));
        assert_eq!(validate("12345"), Err(PseudoError::NoLetter));
    }

    #[test]
    fn lookalikes_have_the_same_form() {
        let base = normalize("alice");
        for p in ["Alice", "ALICE", "Al1ce", "al_ice", "Àlïce", "аlice"] {
            assert_eq!(normalize(p), base, "{p}");
        }
        assert_ne!(normalize("alices"), base);
    }
}
