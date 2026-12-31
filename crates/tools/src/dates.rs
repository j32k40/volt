//! Dates, heures du monde, horodatages et minuteurs.

use crate::{Act, Context, Line};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, Zoned};
use volt_core::lang::Lang;
use volt_core::text::fold;

const DAYS: [[&str; 7]; 2] = [
    [
        "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
    ],
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ],
];
const MONTHS: [[&str; 12]; 2] = [
    [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ],
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
];

fn long(date: Date, lang: Lang) -> String {
    let day = DAYS[lang as usize][date.weekday().to_monday_zero_offset() as usize];
    let month = MONTHS[lang as usize][date.month() as usize - 1];
    match lang {
        Lang::Fr => format!("{day} {} {month} {}", date.day(), date.year()),
        Lang::En => format!("{day}, {month} {}, {}", date.day(), date.year()),
    }
}

/// « 25/12/2026 », « 25/12 » (la prochaine) ou « 2026-12-25 ».
fn parse_date(text: &str, context: &Context) -> Option<Date> {
    if let Ok(date) = text.parse::<Date>() {
        return Some(date);
    }
    let parts: Vec<i16> = text
        .split(['/', '.', '-'])
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let today = context.now.date();
    let (first, second, year) = match parts[..] {
        [a, b] => (a, b, None),
        [a, b, y] => (a, b, Some(if (0..100).contains(&y) { 2000 + y } else { y })),
        _ => return None,
    };
    // Mois d'abord en anglais.
    let (day, month) = match context.lang {
        Lang::Fr => (first, second),
        Lang::En => (second, first),
    };
    let (day, month) = (i8::try_from(day).ok()?, i8::try_from(month).ok()?);
    let of = |year| Date::new(year, month, day).ok();
    match year {
        Some(year) => of(year),
        None => of(today.year())
            .filter(|d| *d >= today)
            .or_else(|| of(today.year() + 1)),
    }
}

pub fn date(text: &str, context: &Context) -> Vec<Line> {
    let today = context.now.date();
    let show = |date: Date| {
        let week = date.iso_week_date().week();
        let about = context.say("Semaine", "Week");
        Line::copy(long(date, context.lang), format!("{date} · {about} {week}"))
    };
    if text.is_empty() {
        return vec![show(today), Line::copy(today.to_string(), "ISO 8601")];
    }
    if text.starts_with(['+', '-'])
        && let Some(span) = parse_span(text)
    {
        return today.checked_add(span).map(show).into_iter().collect();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let (from, to) = match words[..] {
        [one] => (Some(today), parse_date(one, context)),
        [a, b] => (parse_date(a, context), parse_date(b, context)),
        _ => (None, None),
    };
    let (Some(from), Some(to)) = (from, to) else {
        return Vec::new();
    };
    let Ok(span) = from.until(to) else {
        return Vec::new();
    };
    let days = span.get_days();
    let title = format!("{days} {}", context.say("jours", "days"));
    let subtitle = format!("{} → {}", long(from, context.lang), long(to, context.lang));
    let mut count = Line::copy(title, subtitle);
    count.act = Act::Copy(days.to_string());
    vec![count, show(to)]
}

/// « +45 », « -2s » (semaines), « +3m » (mois), « +1a » ou « +1y » (ans).
fn parse_span(text: &str) -> Option<Span> {
    let text = text.replace(' ', "");
    let end = text.find(|c: char| c.is_alphabetic()).unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let n: i64 = number.parse().ok()?;
    let span = Span::new();
    match unit.chars().next().map(|c| c.to_ascii_lowercase()) {
        None | Some('j' | 'd') => span.try_days(n).ok(),
        Some('s' | 'w') => span.try_weeks(n).ok(),
        Some('m') => span.try_months(n).ok(),
        Some('a' | 'y') => span.try_years(n).ok(),
        _ => None,
    }
}

/// Villes dont le nom français diffère, ou absentes de la base des fuseaux.
const CITIES: &[(&str, &str)] = &[
    ("londres", "Europe/London"),
    ("lisbonne", "Europe/Lisbon"),
    ("bruxelles", "Europe/Brussels"),
    ("geneve", "Europe/Zurich"),
    ("geneva", "Europe/Zurich"),
    ("lyon", "Europe/Paris"),
    ("marseille", "Europe/Paris"),
    ("france", "Europe/Paris"),
    ("barcelone", "Europe/Madrid"),
    ("barcelona", "Europe/Madrid"),
    ("milan", "Europe/Rome"),
    ("munich", "Europe/Berlin"),
    ("francfort", "Europe/Berlin"),
    ("vienne", "Europe/Vienna"),
    ("varsovie", "Europe/Warsaw"),
    ("athenes", "Europe/Athens"),
    ("copenhague", "Europe/Copenhagen"),
    ("bucarest", "Europe/Bucharest"),
    ("kiev", "Europe/Kyiv"),
    ("moscou", "Europe/Moscow"),
    ("edimbourg", "Europe/London"),
    ("le caire", "Africa/Cairo"),
    ("alger", "Africa/Algiers"),
    ("tunis", "Africa/Tunis"),
    ("rabat", "Africa/Casablanca"),
    ("dubai", "Asia/Dubai"),
    ("pekin", "Asia/Shanghai"),
    ("beijing", "Asia/Shanghai"),
    ("inde", "Asia/Kolkata"),
    ("bombay", "Asia/Kolkata"),
    ("mumbai", "Asia/Kolkata"),
    ("delhi", "Asia/Kolkata"),
    ("bangalore", "Asia/Kolkata"),
    ("hanoi", "Asia/Bangkok"),
    ("seoul", "Asia/Seoul"),
    ("japon", "Asia/Tokyo"),
    ("japan", "Asia/Tokyo"),
    ("osaka", "Asia/Tokyo"),
    ("singapour", "Asia/Singapore"),
    ("san francisco", "America/Los_Angeles"),
    ("seattle", "America/Los_Angeles"),
    ("las vegas", "America/Los_Angeles"),
    ("californie", "America/Los_Angeles"),
    ("california", "America/Los_Angeles"),
    ("washington", "America/New_York"),
    ("boston", "America/New_York"),
    ("miami", "America/New_York"),
    ("atlanta", "America/New_York"),
    ("montreal", "America/Toronto"),
    ("quebec", "America/Toronto"),
    ("ottawa", "America/Toronto"),
    ("houston", "America/Chicago"),
    ("dallas", "America/Chicago"),
    ("mexico", "America/Mexico_City"),
    ("rio de janeiro", "America/Sao_Paulo"),
    ("canberra", "Australia/Sydney"),
    ("noumea", "Pacific/Noumea"),
    ("utc", "Etc/UTC"),
    ("gmt", "Etc/UTC"),
];

pub fn time(text: &str, context: &Context) -> Vec<Line> {
    let wanted = fold(text);
    if wanted.is_empty() {
        return vec![clock(&context.now, context, "")];
    }
    let mut names: Vec<String> = CITIES
        .iter()
        .filter(|(city, _)| city.starts_with(&wanted))
        .map(|(_, zone)| (*zone).to_owned())
        .collect();
    names.extend(jiff::tz::db().available().filter_map(|zone| {
        let zone = zone.as_str();
        let city = zone.rsplit('/').next()?.replace('_', " ").to_lowercase();
        (zone.contains('/') && city.starts_with(&wanted)).then(|| zone.to_owned())
    }));
    let mut seen = Vec::new();
    names.retain(|n| {
        let new = !seen.contains(n);
        seen.push(n.clone());
        new
    });
    names
        .into_iter()
        .take(6)
        .filter_map(|name| {
            let there = context.now.in_tz(&name).ok()?;
            Some(clock(&there, context, &name.replace('_', " ")))
        })
        .collect()
}

fn clock(at: &Zoned, context: &Context, zone: &str) -> Line {
    let time = format!("{:02}:{:02}", at.hour(), at.minute());
    let gap = (at.offset().seconds() - context.now.offset().seconds()) / 60;
    let gap = match (zone, gap) {
        ("", _) => String::new(),
        (_, 0) => format!(" · {}", context.say("même heure", "same time")),
        _ => {
            let (sign, gap) = (if gap > 0 { '+' } else { '−' }, gap.abs());
            match gap % 60 {
                0 => format!(" · {sign}{} h", gap / 60),
                minutes => format!(" · {sign}{} h {minutes:02}", gap / 60),
            }
        }
    };
    let date = long(at.date(), context.lang);
    let place = if zone.is_empty() {
        String::new()
    } else {
        format!("{zone} · ")
    };
    Line::copy(time, format!("{place}{date}{gap}"))
}

pub fn epoch(text: &str, context: &Context) -> Vec<Line> {
    if text.is_empty() {
        let now = context.now.timestamp();
        return vec![
            Line::copy(
                now.as_second().to_string(),
                context.say("Maintenant, en secondes", "Now, in seconds"),
            ),
            Line::copy(
                now.as_millisecond().to_string(),
                context.say("Maintenant, en millisecondes", "Now, in milliseconds"),
            ),
        ];
    }
    let Ok(n) = text.parse::<i64>() else {
        // Une date donne son horodatage, à minuit.
        return parse_date(text, context)
            .and_then(|d| d.to_zoned(context.now.time_zone().clone()).ok())
            .map(|z| Line::copy(z.timestamp().as_second().to_string(), z.date().to_string()))
            .into_iter()
            .collect();
    };
    // Onze chiffres en secondes mèneraient après l'an 5000 : ce sont des millisecondes.
    let at = if n.unsigned_abs() >= 100_000_000_000 {
        Timestamp::from_millisecond(n)
    } else {
        Timestamp::from_second(n)
    };
    let Ok(at) = at else {
        return Vec::new();
    };
    let show = |zone: TimeZone, about: &str| {
        let z = at.to_zoned(zone);
        Line::copy(z.strftime("%Y-%m-%d %H:%M:%S").to_string(), about)
    };
    vec![
        show(
            context.now.time_zone().clone(),
            context.say("Heure locale", "Local time"),
        ),
        show(TimeZone::UTC, "UTC"),
    ]
}

/// « 10 min thé », « 1h30 », « 45s », « 5 » (minutes).
pub fn timer(text: &str, context: &Context) -> Vec<Line> {
    let mut seconds = 0u32;
    let mut rest = text.trim();
    let mut last_unit = 0;
    loop {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Ok(n) = rest[..digits].parse::<u32>() else {
            break;
        };
        let after = rest[digits..].trim_start();
        let letters = after.len() - after.trim_start_matches(char::is_alphabetic).len();
        let unit = match fold(&after[..letters]).as_str() {
            "h" | "heure" | "heures" | "hour" | "hours" => 3600,
            "m" | "min" | "mn" | "minute" | "minutes" => 60,
            "s" | "sec" | "seconde" | "secondes" | "second" | "seconds" => 1,
            // Un nombre seul : des minutes, sauf après des heures ou des minutes.
            _ => {
                seconds = seconds.saturating_add(n.saturating_mul((last_unit / 60).max(1)));
                if last_unit == 0 {
                    seconds = n.saturating_mul(60);
                }
                rest = after;
                break;
            }
        };
        seconds = seconds.saturating_add(n.saturating_mul(unit));
        last_unit = unit;
        rest = after[letters..].trim_start();
    }
    if !(1..=24 * 3600).contains(&seconds) {
        return Vec::new();
    }
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let mut shown = Vec::new();
    for (n, unit) in [(h, "h"), (m, "min"), (s, "s")] {
        if n > 0 {
            shown.push(format!("{n} {unit}"));
        }
    }
    let shown = shown.join(" ");
    let label = if rest.is_empty() { &shown } else { rest };
    vec![Line {
        title: format!("{} : {label}", context.say("Prévenir", "Remind me")),
        subtitle: format!(
            "{} {shown}, {}",
            context.say("Dans", "In"),
            context.lang.texts().timer_open
        ),
        act: Act::Timer(seconds, label.to_owned()),
        swatch: None,
        emoji: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ask, context};

    #[test]
    fn dates() {
        assert_eq!(ask("date")[0], "jeudi 31 décembre 2026");
        assert_eq!(ask("date +45"), ["dimanche 14 février 2027"]);
        assert_eq!(ask("date -1 m"), ["lundi 30 novembre 2026"]);
        assert_eq!(ask("date 25/12")[0], "359 jours");
        assert_eq!(ask("date 1/1/2026 2026-03-15")[0], "73 jours");
        assert!(ask("date 32/1/2026").is_empty());
        let en = Context {
            lang: Lang::En,
            ..context()
        };
        assert_eq!(
            date("12/25/2027", &en)[1].title,
            "Saturday, December 25, 2027"
        );
    }

    #[test]
    fn world_clock() {
        assert_eq!(ask("heure"), ["14:30"]);
        assert_eq!(ask("heure tokyo"), ["22:30"]);
        assert_eq!(ask("heure Londres"), ["13:30"]);
        assert_eq!(ask("heure new york"), ["08:30"]);
        assert_eq!(ask("heure delhi"), ["19:00"]);
        assert!(ask("heure zzz").is_empty());
    }

    #[test]
    fn timestamps() {
        assert_eq!(ask("epoch 0")[1], "1970-01-01 00:00:00");
        assert_eq!(ask("epoch 1700000000")[1], "2023-11-14 22:13:20");
        assert_eq!(ask("epoch 1700000000000")[1], "2023-11-14 22:13:20");
        assert_eq!(ask("epoch")[0], "1798723800");
        assert_eq!(ask("epoch 1/1/1970"), ["-3600"]);
    }

    #[test]
    fn timers() {
        let of = |text: &str| match timer(text, &context()).pop().map(|l| l.act) {
            Some(Act::Timer(seconds, label)) => Some((seconds, label)),
            _ => None,
        };
        assert_eq!(of("10 min thé"), Some((600, "thé".into())));
        assert_eq!(of("1h30"), Some((5400, "1 h 30 min".into())));
        assert_eq!(of("1h30 four"), Some((5400, "four".into())));
        assert_eq!(of("45s"), Some((45, "45 s".into())));
        assert_eq!(of("5"), Some((300, "5 min".into())));
        assert_eq!(of("5 œufs"), Some((300, "œufs".into())));
        assert_eq!(of("2m30"), Some((150, "2 min 30 s".into())));
        assert_eq!(of("0"), None);
        assert_eq!(of("48 h"), None);
        assert_eq!(of("thé"), None);
    }
}
