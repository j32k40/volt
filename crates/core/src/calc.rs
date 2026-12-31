//! Calculatrice : analyseur descendant, profondeur et longueur bornées.

use crate::lang::Lang;
use crate::number;

const MAX_LEN: usize = 256;
const MAX_DEPTH: u32 = 64;

/// Évalue `input`. `None` si ce n'est pas un calcul, ou s'il n'a pas de résultat
/// fini. Un nombre seul n'est pas un calcul.
pub fn eval(input: &str, lang: Lang) -> Option<f64> {
    let input = input.trim().trim_end_matches('=').trim_end();
    if input.is_empty() || input.len() > MAX_LEN || is_date(input) {
        return None;
    }
    let mut p = Parser {
        chars: input.chars().collect(),
        lang,
        pos: 0,
        depth: 0,
        worked: false,
    };
    let v = p.sum()?.value;
    p.spaces();
    (p.pos == p.chars.len() && p.worked && v.is_finite()).then_some(v)
}

/// « 2024-10-12 » ou « 12/10/2024 » : un début de nom de fichier, pas un calcul.
fn is_date(input: &str) -> bool {
    ['-', '/'].into_iter().any(|separator| {
        let parts: Vec<&str> = input.split(separator).collect();
        if !parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) {
            return false;
        }
        let (year, a, b) = match (parts.iter().map(|p| p.len()).collect::<Vec<_>>())[..] {
            [4, 1..=2, 1..=2] => (parts[0], parts[1], parts[2]),
            [1..=2, 1..=2, 4] => (parts[2], parts[0], parts[1]),
            _ => return false,
        };
        let [year, a, b] = [year, a, b].map(|p| p.parse::<u32>().unwrap_or(0));
        // Le mois vient avant ou après le jour, selon les pays.
        let is_day_and_month = |m, d| (1..=12).contains(&m) && (1..=31).contains(&d);
        (1900..=2100).contains(&year) && (is_day_and_month(a, b) || is_day_and_month(b, a))
    })
}

/// 12 chiffres significatifs : 0,1 + 0,2 s'affiche « 0.3 ».
pub fn format(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let magnitude = v.abs().log10().floor() as i32;
    if !(-6..15).contains(&magnitude) {
        let s = format!("{v:.11e}");
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        return format!("{}e{exp}", trim_zeros(mantissa));
    }
    let decimals = (11 - magnitude).clamp(0, 17) as usize;
    trim_zeros(&format!("{v:.decimals$}")).to_owned()
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

struct Value {
    value: f64,
    /// Vrai pour « 10% » seul : `200 + 10%` vaut 220.
    percent: bool,
}

struct Parser {
    chars: Vec<char>,
    lang: Lang,
    pos: usize,
    depth: u32,
    worked: bool,
}

impl Parser {
    fn spaces(&mut self) {
        while self.chars.get(self.pos).is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.spaces();
        self.chars.get(self.pos).copied()
    }

    fn eat(&mut self, options: &[char]) -> Option<char> {
        let c = self.peek().filter(|c| options.contains(c))?;
        self.pos += 1;
        Some(c)
    }

    fn sum(&mut self) -> Option<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut left = self.product()?;
        while let Some(op) = self.eat(&['+', '-', '−']) {
            let right = self.product()?;
            let amount = if right.percent {
                left.value * right.value
            } else {
                right.value
            };
            let mut value = if op == '+' {
                left.value + amount
            } else {
                left.value - amount
            };
            // Reste d'arrondi : 0,1 + 0,2 - 0,3 vaut 0, pas 5,5e-17. Entre entiers, il n'y en
            // a pas.
            let whole = left.value.fract() == 0.0 && amount.fract() == 0.0;
            if !whole && value.abs() <= 4.0 * f64::EPSILON * left.value.abs().max(amount.abs()) {
                value = 0.0;
            }
            left = Value {
                value,
                percent: false,
            };
            self.worked = true;
        }
        self.depth -= 1;
        Some(left)
    }

    fn product(&mut self) -> Option<Value> {
        let mut left = self.unary()?;
        while let Some(op) = self.eat(&['*', '×', '/', '÷', '%']) {
            let right = self.unary()?.value;
            left = Value {
                value: match op {
                    '*' | '×' => left.value * right,
                    '%' => left.value % right,
                    _ => left.value / right,
                },
                percent: false,
            };
            self.worked = true;
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<Value> {
        let mut negative = false;
        while let Some(c) = self.eat(&['-', '−', '+']) {
            negative ^= c != '+';
        }
        let mut v = self.power()?;
        if negative {
            v.value = -v.value;
        }
        Some(v)
    }

    fn power(&mut self) -> Option<Value> {
        let base = self.atom()?;
        if self.eat(&['^']).is_some() {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return None;
            }
            let exp = self.unary()?.value;
            self.depth -= 1;
            self.worked = true;
            return Some(Value {
                value: base.powf(exp),
                percent: false,
            });
        }
        if self.percent_suffix() {
            self.worked = true;
            return Some(Value {
                value: base / 100.0,
                percent: true,
            });
        }
        Some(Value {
            value: base,
            percent: false,
        })
    }

    /// `%` est un pourcentage, sauf s'il est suivi d'un opérande (reste).
    fn percent_suffix(&mut self) -> bool {
        if self.peek() != Some('%') {
            return false;
        }
        let start = self.pos;
        self.pos += 1;
        let modulo = self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '(' | '.' | ','));
        if modulo {
            self.pos = start;
        }
        !modulo
    }

    fn atom(&mut self) -> Option<f64> {
        let c = self.peek()?;
        if c == '(' {
            self.pos += 1;
            let v = self.sum()?.value;
            self.eat(&[')'])?;
            return Some(v);
        }
        if c.is_ascii_digit() || c == '.' || c == ',' {
            return self.number();
        }
        self.name()
    }

    fn number(&mut self) -> Option<f64> {
        let (mut text, len) = number::read(&self.chars[self.pos..], self.lang)?;
        self.pos += len;
        // « 1e3 », mais pas « 2e » (constante) ni « 2e+x ».
        if matches!(self.chars.get(self.pos), Some('e' | 'E')) {
            let sign = usize::from(matches!(self.chars.get(self.pos + 1), Some('+' | '-')));
            let digits = self.pos + 1 + sign;
            if self.chars.get(digits).is_some_and(char::is_ascii_digit) {
                text.extend(&self.chars[self.pos..digits]);
                self.pos = digits;
                while let Some(c) = self.chars.get(self.pos).filter(|c| c.is_ascii_digit()) {
                    text.push(*c);
                    self.pos += 1;
                }
            }
        }
        text.parse().ok()
    }

    fn name(&mut self) -> Option<f64> {
        let start = self.pos;
        while self.chars.get(self.pos).is_some_and(|c| c.is_alphabetic()) {
            self.pos += 1;
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        let name = name.to_lowercase();
        let constant = match name.as_str() {
            "pi" | "π" => Some(std::f64::consts::PI),
            "e" => Some(std::f64::consts::E),
            _ => None,
        };
        if constant.is_some() {
            return constant;
        }
        let f: fn(f64) -> f64 = match name.as_str() {
            "sqrt" | "racine" => f64::sqrt,
            "sin" => f64::sin,
            "cos" => f64::cos,
            "tan" => f64::tan,
            "ln" => f64::ln,
            "log" => f64::log10,
            "abs" => f64::abs,
            "round" | "arrondi" => f64::round,
            _ => return None,
        };
        self.eat(&['('])?;
        let v = self.sum()?.value;
        self.eat(&[')'])?;
        self.worked = true;
        Some(f(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(s: &str) -> Option<String> {
        eval(s, Lang::Fr).map(format)
    }

    #[test]
    fn arithmetic() {
        for (input, want) in [
            ("1+2*3", "7"),
            ("(1+2)*3", "9"),
            ("2^3^2", "512"),
            ("-2^2", "-4"),
            ("2^-1", "0.5"),
            ("0,1+0,2", "0.3"),
            ("10 / 4 =", "2.5"),
            ("7 × 6 ÷ 2", "21"),
            ("racine(16) + 1e3", "1004"),
            ("200 + 10%", "220"),
            ("200 - 10%", "180"),
            ("50% * 80", "40"),
            ("10 % 3", "1"),
            ("2*pi", "6.28318530718"),
            ("2^100", "1.26765060023e30"),
            ("1000000 * 1000000", "1000000000000"),
            ("1 000 + 1", "1001"),
            ("1,000 + 1", "2"),
            ("0,1 + 0,2 - 0,3", "0"),
            ("12/4/2", "1.5"),
            ("1234567890123456 - 1234567890123455", "1"),
            ("9007199254740992 - 9007199254740990", "2"),
            ("1500/10/2", "75"),
            ("5000/10/5", "100"),
            ("2000-50-25", "1925"),
        ] {
            assert_eq!(show(input).as_deref(), Some(want), "{input}");
        }
    }

    #[test]
    fn english_thousands() {
        assert_eq!(eval("1,000 + 1", Lang::En), Some(1001.0));
        assert_eq!(eval("1,234.5 * 2", Lang::En), Some(2469.0));
    }

    #[test]
    fn not_a_calculation() {
        for input in [
            "",
            "42",
            "-5",
            "(3)",
            "pi",
            "e",
            "1/0",
            "1+",
            "(1+2",
            "1..2+1",
            "chat",
            "2 chats",
            "sqrt(-1)",
            "c++",
            "1,2,3+1",
            "2024-10-12",
            "12/10/2024",
            "10/25/2024",
        ] {
            assert_eq!(eval(input, Lang::Fr), None, "{input}");
        }
    }

    #[test]
    fn hostile_nesting_is_refused() {
        assert_eq!(eval(&format!("{}1", "(".repeat(250)), Lang::Fr), None);
        assert_eq!(eval(&"2^".repeat(120), Lang::Fr), None);
        assert_eq!(eval(&"1+".repeat(5_000), Lang::Fr), None);
    }
}
