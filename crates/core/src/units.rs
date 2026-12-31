//! Conversions d'unités hors ligne : « 10 km en miles », « 72 f to c ».

use crate::lang::Lang;
use crate::number;

/// Aucun nombre utile n'est plus long.
const MAX_NUMBER: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dim {
    Length,
    Mass,
    Temperature,
    Volume,
    Area,
    Speed,
    Time,
    Data,
    Energy,
    Pressure,
}

struct Unit {
    /// Le premier nom sert à l'affichage.
    names: &'static [&'static str],
    dim: Dim,
    factor: f64,
    offset: f64,
}

const fn u(names: &'static [&'static str], dim: Dim, factor: f64) -> Unit {
    Unit {
        names,
        dim,
        factor,
        offset: 0.0,
    }
}

const fn t(names: &'static [&'static str], factor: f64, offset: f64) -> Unit {
    Unit {
        names,
        dim: Dim::Temperature,
        factor,
        offset,
    }
}

/// Valeur de base = valeur × facteur + décalage. Les noms sont comparés d'abord
/// tels quels (Mb ≠ MB), puis sans casse ni accents.
static UNITS: &[Unit] = &[
    u(
        &[
            "mm",
            "millimetre",
            "millimetres",
            "millimeter",
            "millimeters",
        ],
        Dim::Length,
        1e-3,
    ),
    u(
        &[
            "cm",
            "centimetre",
            "centimetres",
            "centimeter",
            "centimeters",
        ],
        Dim::Length,
        1e-2,
    ),
    u(
        &["m", "metre", "metres", "meter", "meters"],
        Dim::Length,
        1.0,
    ),
    u(
        &["km", "kilometre", "kilometres", "kilometer", "kilometers"],
        Dim::Length,
        1e3,
    ),
    u(
        &["in", "inch", "inches", "pouce", "pouces", "\""],
        Dim::Length,
        0.0254,
    ),
    u(
        &["ft", "foot", "feet", "pied", "pieds"],
        Dim::Length,
        0.3048,
    ),
    u(&["yd", "yard", "yards"], Dim::Length, 0.9144),
    u(&["mi", "mile", "miles"], Dim::Length, 1609.344),
    u(
        &[
            "nmi",
            "mille marin",
            "milles marins",
            "nautical mile",
            "nautical miles",
        ],
        Dim::Length,
        1852.0,
    ),
    u(
        &[
            "mg",
            "milligramme",
            "milligrammes",
            "milligram",
            "milligrams",
        ],
        Dim::Mass,
        1e-6,
    ),
    u(
        &["g", "gramme", "grammes", "gram", "grams"],
        Dim::Mass,
        1e-3,
    ),
    u(
        &[
            "kg",
            "kilo",
            "kilos",
            "kilogramme",
            "kilogrammes",
            "kilogram",
            "kilograms",
        ],
        Dim::Mass,
        1.0,
    ),
    u(&["t", "tonne", "tonnes"], Dim::Mass, 1e3),
    u(
        &["oz", "once", "onces", "ounce", "ounces"],
        Dim::Mass,
        0.028349523125,
    ),
    u(
        &["lb", "lbs", "livre", "livres", "pound", "pounds"],
        Dim::Mass,
        0.45359237,
    ),
    t(&["°C", "c", "celsius"], 1.0, 273.15),
    t(&["°F", "f", "fahrenheit"], 5.0 / 9.0, 459.67 * 5.0 / 9.0),
    t(&["K", "kelvin", "kelvins"], 1.0, 0.0),
    u(
        &[
            "ml",
            "millilitre",
            "millilitres",
            "milliliter",
            "milliliters",
        ],
        Dim::Volume,
        1e-3,
    ),
    u(
        &[
            "cl",
            "centilitre",
            "centilitres",
            "centiliter",
            "centiliters",
        ],
        Dim::Volume,
        1e-2,
    ),
    u(
        &["l", "litre", "litres", "liter", "liters"],
        Dim::Volume,
        1.0,
    ),
    u(&["m³", "m3"], Dim::Volume, 1e3),
    u(&["gal", "gallon", "gallons"], Dim::Volume, 3.785411784),
    u(&["fl oz", "floz"], Dim::Volume, 0.0295735295625),
    u(&["m²", "m2"], Dim::Area, 1.0),
    u(&["km²", "km2"], Dim::Area, 1e6),
    u(&["ha", "hectare", "hectares"], Dim::Area, 1e4),
    u(&["ft²", "ft2", "sqft"], Dim::Area, 0.09290304),
    u(&["acre", "acres"], Dim::Area, 4046.8564224),
    u(&["m/s"], Dim::Speed, 1.0),
    u(&["km/h", "kmh", "kph"], Dim::Speed, 1.0 / 3.6),
    u(&["mph"], Dim::Speed, 0.44704),
    u(
        &["kn", "noeud", "noeuds", "knot", "knots"],
        Dim::Speed,
        1852.0 / 3600.0,
    ),
    u(
        &[
            "ms",
            "milliseconde",
            "millisecondes",
            "millisecond",
            "milliseconds",
        ],
        Dim::Time,
        1e-3,
    ),
    u(
        &["s", "sec", "seconde", "secondes", "second", "seconds"],
        Dim::Time,
        1.0,
    ),
    u(&["min", "minute", "minutes"], Dim::Time, 60.0),
    u(
        &["h", "heure", "heures", "hour", "hours"],
        Dim::Time,
        3600.0,
    ),
    u(&["j", "jour", "jours", "day", "days"], Dim::Time, 86_400.0),
    u(
        &["sem", "semaine", "semaines", "week", "weeks"],
        Dim::Time,
        604_800.0,
    ),
    u(&["bit", "bits"], Dim::Data, 0.125),
    u(
        &["o", "B", "octet", "octets", "byte", "bytes"],
        Dim::Data,
        1.0,
    ),
    u(&["ko", "KB", "kB"], Dim::Data, 1e3),
    u(&["Mo", "MB"], Dim::Data, 1e6),
    u(&["Go", "GB"], Dim::Data, 1e9),
    u(&["To", "TB"], Dim::Data, 1e12),
    u(&["Kio", "KiB"], Dim::Data, 1024.0),
    u(&["Mio", "MiB"], Dim::Data, 1_048_576.0),
    u(&["Gio", "GiB"], Dim::Data, 1_073_741_824.0),
    u(&["Tio", "TiB"], Dim::Data, 1_099_511_627_776.0),
    // Après les octets, qui l'emportent ainsi quand la casse est approximative.
    u(&["Mb", "Mbit", "megabit", "megabits"], Dim::Data, 125e3),
    u(&["Gb", "Gbit", "gigabit", "gigabits"], Dim::Data, 125e6),
    u(&["J", "joule", "joules"], Dim::Energy, 1.0),
    u(&["kJ", "kilojoule", "kilojoules"], Dim::Energy, 1e3),
    u(&["cal", "calorie", "calories"], Dim::Energy, 4.184),
    u(
        &["kcal", "kilocalorie", "kilocalories"],
        Dim::Energy,
        4184.0,
    ),
    u(&["Wh"], Dim::Energy, 3600.0),
    u(&["kWh"], Dim::Energy, 3.6e6),
    u(&["Pa", "pascal", "pascals"], Dim::Pressure, 1.0),
    u(&["hPa", "mbar"], Dim::Pressure, 100.0),
    u(&["bar", "bars"], Dim::Pressure, 1e5),
    u(&["psi"], Dim::Pressure, 6894.757293168),
    u(&["atm"], Dim::Pressure, 101_325.0),
];

/// Toutes les unités que `name` peut désigner, la casse exacte en premier.
fn lookup(name: &str) -> Vec<&'static Unit> {
    let exact = UNITS.iter().filter(|x| x.names.contains(&name));
    let folded = crate::text::fold(name);
    let loose = UNITS
        .iter()
        .filter(|x| x.names.iter().any(|n| crate::text::fold(n) == folded));
    exact.chain(loose).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    pub value: f64,
    pub unit: &'static str,
}

pub fn convert(input: &str, lang: Lang) -> Option<Conversion> {
    let input = input.trim();
    let (negative, input) = match input.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, input),
    };
    let chars: Vec<char> = input.chars().take(MAX_NUMBER).collect();
    let (amount, len) = number::read(&chars, lang)?;
    let amount: f64 = amount.parse().ok()?;
    let amount = if negative { -amount } else { amount };
    let words: Vec<&str> = input[input.char_indices().nth(len)?.0..]
        .split_whitespace()
        .collect();
    // Le séparateur n'est jamais le premier mot : « 10 in to cm » reste lisible.
    let split = (1..words.len()).find(|&i| {
        matches!(
            words[i].to_lowercase().as_str(),
            "en" | "to" | "in" | "vers" | "->" | "="
        )
    })?;
    let from = lookup(&words[..split].join(" "));
    let to = lookup(&words[split + 1..].join(" "));
    let (from, to) = from
        .iter()
        .flat_map(|f| to.iter().map(move |t| (*f, *t)))
        .find(|(f, t)| f.dim == t.dim)?;
    let base = amount * from.factor + from.offset;
    if from.dim == Dim::Temperature && base < 0.0 {
        return None;
    }
    let value = (base - to.offset) / to.factor;
    value.is_finite().then_some(Conversion {
        value,
        unit: to.names[0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(s: &str) -> Option<String> {
        convert(s, Lang::Fr).map(|c| format!("{} {}", crate::calc::format(c.value), c.unit))
    }

    #[test]
    fn conversions() {
        for (input, want) in [
            ("10 km en miles", "6.21371192237 mi"),
            ("10 in to cm", "25.4 cm"),
            ("10 cm in in", "3.93700787402 in"),
            ("72 f to c", "22.2222222222 °C"),
            ("-40 °C en °F", "-40 °F"),
            ("1,5 kg en g", "1500 g"),
            ("1 500 m en km", "1.5 km"),
            ("1Go en Mo", "1000 Mo"),
            ("100 Mb en MB", "12.5 Mo"),
            // Sans la casse exacte, ce sont des octets : personne ne tape « gb » pour des bits.
            ("500 gb en to", "0.5 To"),
            ("1 tb to gb", "1000 Go"),
            ("100 mb en mo", "100 Mo"),
            ("10 kb in mb", "0.01 Mo"),
            ("8 mbit en mo", "1 Mo"),
            ("1 GiB to MiB", "1024 Mio"),
            ("90 km/h en m/s", "25 m/s"),
            ("2 mètres en pieds", "6.56167979003 ft"),
            ("1 mille marin en km", "1.852 km"),
        ] {
            assert_eq!(show(input).as_deref(), Some(want), "{input}");
        }
    }

    #[test]
    fn english_thousands() {
        let km = convert("1,500 m to km", Lang::En).unwrap();
        assert_eq!((km.value, km.unit), (1.5, "km"));
    }

    #[test]
    fn refused() {
        for input in [
            "10 km",
            "10 km en kg",
            "km en m",
            "10 en m",
            "-300 c en k",
            "chat en ligne",
            "",
            "é",
        ] {
            assert_eq!(show(input), None, "{input}");
        }
    }

    #[test]
    fn exact_names_are_unique() {
        let mut names: Vec<_> = UNITS.iter().flat_map(|u| u.names).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n);
    }
}
