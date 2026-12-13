//! Strong random passwords, from the operating system's secure random source.

use zeroize::Zeroizing;

const LOWER: &str = "abcdefghijkmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &str = "23456789";
/// Symbols that almost every site accepts.
const SYMBOLS: &str = "!@#$%^&*-_=+?";

pub const MIN_LENGTH: usize = 8;
pub const MAX_LENGTH: usize = 64;

/// What the generator makes. Look-alike characters (l, I, O, 0, 1) are left out so a
/// password can be read off the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub length: usize,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            length: 20,
            upper: true,
            digits: true,
            symbols: true,
        }
    }
}

/// A uniformly random index below `n`, without bias (rejection sampling).
fn index(n: usize) -> Result<usize, String> {
    debug_assert!(n > 0 && n <= 256);
    let limit = 256 - 256 % n;
    loop {
        let mut byte = [0u8; 1];
        getrandom::fill(&mut byte).map_err(|e| format!("no secure randomness: {e}"))?;
        if (byte[0] as usize) < limit {
            return Ok(byte[0] as usize % n);
        }
    }
}

/// A new password. Every kind of character that is switched on appears at least once.
pub fn generate(options: Options) -> Result<Zeroizing<String>, String> {
    let length = options.length.clamp(MIN_LENGTH, MAX_LENGTH);
    let mut sets = vec![LOWER];
    if options.upper {
        sets.push(UPPER);
    }
    if options.digits {
        sets.push(DIGITS);
    }
    if options.symbols {
        sets.push(SYMBOLS);
    }
    let all: Vec<char> = sets.iter().flat_map(|s| s.chars()).collect();
    loop {
        let mut password = Zeroizing::new(String::with_capacity(length));
        for _ in 0..length {
            password.push(all[index(all.len())?]);
        }
        if sets
            .iter()
            .all(|set| password.chars().any(|c| set.contains(c)))
        {
            return Ok(password);
        }
    }
}

/// A rough strength label for a password typed by hand, for the master password form.
pub fn strength(password: &str) -> &'static str {
    let length = password.chars().count();
    let kinds = [
        password.chars().any(|c| c.is_lowercase()),
        password.chars().any(|c| c.is_uppercase()),
        password.chars().any(|c| c.is_ascii_digit()),
        password.chars().any(|c| !c.is_alphanumeric()),
    ]
    .iter()
    .filter(|k| **k)
    .count();
    match (length, kinds) {
        (0..12, _) => "too short",
        (12..16, 0..3) => "weak",
        (12..16, _) | (16..20, _) => "good",
        _ => "strong",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_character_kinds() {
        for length in [MIN_LENGTH, 20, MAX_LENGTH] {
            let p = generate(Options {
                length,
                ..Options::default()
            })
            .unwrap();
            assert_eq!(p.chars().count(), length);
            assert!(p.chars().any(|c| LOWER.contains(c)));
            assert!(p.chars().any(|c| UPPER.contains(c)));
            assert!(p.chars().any(|c| DIGITS.contains(c)));
            assert!(p.chars().any(|c| SYMBOLS.contains(c)));
        }
        let plain = generate(Options {
            length: 30,
            upper: false,
            digits: false,
            symbols: false,
        })
        .unwrap();
        assert!(plain.chars().all(|c| LOWER.contains(c)));
        assert_eq!(
            generate(Options {
                length: 2,
                ..Options::default()
            })
            .unwrap()
            .len(),
            MIN_LENGTH
        );
    }

    #[test]
    fn passwords_differ() {
        let a = generate(Options::default()).unwrap();
        let b = generate(Options::default()).unwrap();
        assert_ne!(*a, *b);
    }

    #[test]
    fn strength_labels() {
        assert_eq!(strength("short"), "too short");
        assert_eq!(strength("abcdefghijkl"), "weak");
        assert_eq!(strength("Abcdefghij1!"), "good");
        assert_eq!(strength("correct horse battery staple"), "strong");
    }
}
