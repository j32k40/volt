//! Tirages au sort : mots de passe, identifiants, dés.

use crate::{Act, Context, Line};
use sha2::{Digest, Sha256};

/// Suite d'octets imprévisible tirée de la graine, qui vient elle-même de Windows.
struct Random {
    seed: [u8; 32],
    count: u64,
    left: Vec<u8>,
}

impl Random {
    /// `purpose` sépare les tirages : deux outils ne donnent jamais la même suite.
    fn new(context: &Context, purpose: &str) -> Self {
        let mut hash = Sha256::new();
        hash.update(context.seed);
        hash.update(purpose);
        Self {
            seed: hash.finalize().into(),
            count: 0,
            left: Vec::new(),
        }
    }

    fn byte(&mut self) -> u8 {
        if self.left.is_empty() {
            let mut hash = Sha256::new();
            hash.update(self.seed);
            hash.update(self.count.to_le_bytes());
            self.count += 1;
            self.left = hash.finalize().to_vec();
        }
        self.left.pop().unwrap_or_default()
    }

    /// Nombre de 0 à `below` exclu, toutes les valeurs ayant la même chance.
    fn below(&mut self, below: u64) -> u64 {
        let fair = u64::MAX - u64::MAX % below.max(1);
        loop {
            let n = u64::from_le_bytes(std::array::from_fn(|_| self.byte()));
            if n < fair {
                return n % below.max(1);
            }
        }
    }
}

const LOWER: &str = "abcdefghijkmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &str = "23456789";
const SIGNS: &str = "!#$%&*+-=?@_";

pub fn password(text: &str, context: &Context) -> Vec<Line> {
    let len = match text {
        "" => 20,
        _ => match text.parse::<usize>() {
            Ok(n) if (8..=128).contains(&n) => n,
            _ => return Vec::new(),
        },
    };
    let kinds: [(&[&str], _); 2] = [
        (
            &[LOWER, UPPER, DIGITS, SIGNS],
            context.say("Lettres, chiffres et signes", "Letters, digits and symbols"),
        ),
        (
            &[LOWER, UPPER, DIGITS],
            context.say("Lettres et chiffres", "Letters and digits"),
        ),
    ];
    kinds
        .map(|(sets, about)| {
            let word = draw(&mut Random::new(context, about), sets, len);
            Line {
                title: word.clone(),
                subtitle: format!("{about} · {len}"),
                act: Act::CopySecret(word),
                swatch: None,
                emoji: None,
            }
        })
        .into()
}

/// Mot de passe qui contient au moins un caractère de chaque sorte.
fn draw(random: &mut Random, sets: &[&str], len: usize) -> String {
    let all: Vec<char> = sets.iter().flat_map(|s| s.chars()).collect();
    loop {
        let word: String = (0..len)
            .map(|_| all[random.below(all.len() as u64) as usize])
            .collect();
        if sets.iter().all(|s| word.contains(|c| s.contains(c))) {
            return word;
        }
    }
}

pub fn uuid(text: &str, context: &Context) -> Vec<Line> {
    if !text.is_empty() {
        return Vec::new();
    }
    let mut random = Random::new(context, "uuid");
    let mut b: [u8; 16] = std::array::from_fn(|_| random.byte());
    b[6] = b[6] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    let text = [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-");
    vec![
        Line::copy(text.clone(), "UUID v4"),
        Line::copy(text.to_uppercase(), "UUID v4"),
    ]
}

pub fn random(text: &str, context: &Context) -> Vec<Line> {
    let mut random = Random::new(context, "hasard");
    // « a, b, c » : un choix.
    if text.contains(',') {
        let choices: Vec<&str> = text
            .split(',')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect();
        if choices.is_empty() {
            return Vec::new();
        }
        let chosen = choices[random.below(choices.len() as u64) as usize];
        return vec![Line::copy(chosen, text)];
    }
    // « 2d6 » : des dés.
    if let Some((count, faces)) = text.split_once(['d', 'D'])
        && let Ok(count) = if count.is_empty() {
            Ok(1)
        } else {
            count.parse::<u64>()
        }
        && let Ok(faces) = faces.parse::<u64>()
    {
        if !(1..=50).contains(&count) || !(2..=1_000).contains(&faces) {
            return Vec::new();
        }
        let rolls: Vec<u64> = (0..count).map(|_| random.below(faces) + 1).collect();
        let shown: Vec<String> = rolls.iter().map(u64::to_string).collect();
        let total = rolls.iter().sum::<u64>().to_string();
        return vec![Line::copy(total, shown.join(" + "))];
    }
    let numbers: Option<Vec<i64>> = text.split_whitespace().map(|n| n.parse().ok()).collect();
    let (from, to) = match numbers.as_deref() {
        Some([]) => (1, 100),
        Some([to]) => (1, *to),
        Some([from, to]) => (*from, *to),
        _ => return Vec::new(),
    };
    let Some(span) = to
        .checked_sub(from)
        .and_then(|s| u64::try_from(s).ok())
        .and_then(|s| s.checked_add(1))
    else {
        return Vec::new();
    };
    let number = from + random.below(span) as i64;
    let coin = match random.below(2) {
        0 => context.say("Pile", "Heads"),
        _ => context.say("Face", "Tails"),
    };
    let mut lines = vec![Line::copy(number.to_string(), format!("{from} – {to}"))];
    if text.is_empty() {
        lines.push(Line::copy(coin, context.say("Pile ou face", "Coin flip")));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ask, context};

    #[test]
    fn passwords_are_strong_stable_and_never_the_same() {
        let first = ask("mdp 24");
        assert_eq!(first, ask("mdp 24"));
        assert_ne!(first[0], first[1]);
        for word in &first {
            assert_eq!(word.len(), 24);
            assert!(word.contains(|c: char| c.is_ascii_digit()));
        }
        assert!(first[0].contains(|c| SIGNS.contains(c)));
        let other = Context {
            seed: [8; 32],
            ..context()
        };
        assert_ne!(password("24", &other)[0].title, first[0]);
        assert!(matches!(password("", &other)[0].act, Act::CopySecret(_)));
        assert!(ask("mdp 3").is_empty());
    }

    #[test]
    fn draws_stay_in_range_and_reach_every_value() {
        let mut random = Random::new(&context(), "essai");
        let mut seen = [0; 6];
        for _ in 0..600 {
            seen[random.below(6) as usize] += 1;
        }
        assert!(seen.iter().all(|n| (50..150).contains(n)), "{seen:?}");
        let roll: u64 = ask("hasard 3d6")[0].parse().unwrap();
        assert!((3..=18).contains(&roll));
        assert!(["thé", "café"].contains(&ask("hasard thé, café")[0].as_str()));
        assert_eq!(ask("hasard 5 5"), ["5"]);
        assert!(ask("hasard 5 1").is_empty());
    }

    #[test]
    fn uuid_has_the_right_shape() {
        let id = &ask("uuid")[0];
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(b"89ab".contains(&id.as_bytes()[19]));
    }
}
