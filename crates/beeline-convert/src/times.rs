//! Time zones: `15:00 London to Tokyo`, `3pm EST`, `time in Tokyo`. The rules
//! (offsets, daylight saving time) are Windows' own, asked through [`Clock`].

use crate::{Conversion, is_connector, source_and_target, target};

const DAY: i64 = 24 * 60;

/// What the conversion needs to know from Windows.
pub struct Clock<'a> {
    /// Minutes since 1970, UTC.
    pub now: i64,
    /// Windows shows `3:00 PM` instead of `15:00`.
    pub twelve_hour: bool,
    /// Minutes ahead of UTC at a moment (minutes since 1970, UTC): of the zone with
    /// this Windows name, or of this PC for `None`.
    pub offset: &'a dyn Fn(Option<&str>, i64) -> Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Zone {
    /// This PC's time zone.
    Here,
    /// A Windows time zone, with its daylight saving time.
    Windows(&'static str),
    /// Always this many minutes ahead of UTC.
    Fixed(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// As shown; typing it finds the place again (empty: here).
    name: String,
    zone: Zone,
}

/// Abbreviations with a fixed offset (minutes). `EST` is always UTC−5; `ET` follows the clocks.
const ABBREVIATIONS: [(&str, i64); 28] = [
    ("UTC", 0),
    ("GMT", 0),
    ("WET", 0),
    ("BST", 60),
    ("WEST", 60),
    ("CET", 60),
    ("CEST", 120),
    ("EET", 120),
    ("EEST", 180),
    ("MSK", 180),
    ("IST", 330),
    ("SGT", 480),
    ("HKT", 480),
    ("AWST", 480),
    ("JST", 540),
    ("KST", 540),
    ("AEST", 600),
    ("AEDT", 660),
    ("NZST", 720),
    ("NZDT", 780),
    ("EST", -300),
    ("EDT", -240),
    ("CST", -360),
    ("CDT", -300),
    ("MST", -420),
    ("MDT", -360),
    ("PST", -480),
    ("PDT", -420),
];

/// Windows time zone, then its places: the name shown, then other names (lower case).
const PLACES: &[(&str, &[&[&str]])] = &[
    ("Eastern Standard Time", &[
        &["Eastern Time", "et", "eastern"],
        &["New York", "nyc", "new york city"],
        &["Boston"],
        &["Washington", "washington dc"],
        &["Miami"],
        &["Atlanta"],
        &["Toronto"],
        &["Montreal"],
    ]),
    ("Central Standard Time", &[
        &["Central Time", "ct", "central"],
        &["Chicago"],
        &["Dallas"],
        &["Houston"],
        &["Austin"],
    ]),
    ("Mountain Standard Time", &[&["Mountain Time", "mt", "mountain"], &["Denver"]]),
    ("US Mountain Standard Time", &[&["Phoenix", "arizona"]]),
    ("Pacific Standard Time", &[
        &["Pacific Time", "pt", "pacific"],
        &["Los Angeles", "la", "california"],
        &["San Francisco", "sf"],
        &["Seattle"],
        &["San Diego"],
        &["Las Vegas"],
    ]),
    ("Alaskan Standard Time", &[&["Anchorage", "alaska"]]),
    ("Hawaiian Standard Time", &[&["Honolulu", "hawaii"]]),
    ("Atlantic Standard Time", &[&["Halifax"]]),
    ("Central Standard Time (Mexico)", &[&["Mexico City"]]),
    ("SA Pacific Standard Time", &[&["Bogota", "bogotá", "colombia"], &["Lima", "peru"]]),
    ("Pacific SA Standard Time", &[&["Santiago", "chile"]]),
    ("Argentina Standard Time", &[&["Buenos Aires", "argentina"]]),
    ("E. South America Standard Time", &[&["Sao Paulo", "são paulo"], &["Rio de Janeiro", "rio"]]),
    ("Greenwich Standard Time", &[&["Reykjavik", "iceland"]]),
    ("GMT Standard Time", &[
        &["London", "uk", "england", "britain"],
        &["Edinburgh", "scotland"],
        &["Dublin", "ireland"],
        &["Lisbon", "portugal"],
    ]),
    ("Central Europe Standard Time", &[
        &["Prague", "praha", "czechia", "czech republic"],
        &["Bratislava", "slovakia"],
        &["Budapest", "hungary"],
        &["Belgrade", "serbia"],
        &["Ljubljana", "slovenia"],
    ]),
    ("Central European Standard Time", &[&["Warsaw", "poland"], &["Zagreb", "croatia"], &["Sarajevo"]]),
    ("W. Europe Standard Time", &[
        &["Berlin", "germany"],
        &["Munich"],
        &["Frankfurt"],
        &["Hamburg"],
        &["Vienna", "austria"],
        &["Zurich", "zürich", "switzerland"],
        &["Geneva"],
        &["Rome", "italy"],
        &["Milan"],
        &["Amsterdam", "netherlands"],
        &["Stockholm", "sweden"],
        &["Oslo", "norway"],
    ]),
    ("Romance Standard Time", &[
        &["Paris", "france"],
        &["Madrid", "spain"],
        &["Barcelona"],
        &["Brussels", "belgium"],
        &["Copenhagen", "denmark"],
    ]),
    ("FLE Standard Time", &[
        &["Helsinki", "finland"],
        &["Kyiv", "kiev", "ukraine"],
        &["Vilnius", "lithuania"],
        &["Riga", "latvia"],
        &["Tallinn", "estonia"],
        &["Sofia", "bulgaria"],
    ]),
    ("GTB Standard Time", &[&["Athens", "greece"], &["Bucharest", "romania"]]),
    ("Turkey Standard Time", &[&["Istanbul", "turkey"], &["Ankara"]]),
    ("Russian Standard Time", &[&["Moscow"]]),
    ("Israel Standard Time", &[&["Jerusalem", "israel"], &["Tel Aviv"]]),
    ("Egypt Standard Time", &[&["Cairo", "egypt"]]),
    ("South Africa Standard Time", &[&["Johannesburg", "south africa"], &["Cape Town"]]),
    ("W. Central Africa Standard Time", &[&["Lagos", "nigeria"]]),
    ("E. Africa Standard Time", &[&["Nairobi", "kenya"]]),
    ("Arab Standard Time", &[&["Riyadh", "saudi arabia"], &["Doha", "qatar"]]),
    ("Arabian Standard Time", &[&["Dubai", "uae"], &["Abu Dhabi"]]),
    ("Iran Standard Time", &[&["Tehran", "iran"]]),
    ("Pakistan Standard Time", &[&["Karachi", "pakistan"]]),
    ("India Standard Time", &[
        &["Delhi", "new delhi", "india"],
        &["Mumbai"],
        &["Bangalore", "bengaluru"],
        &["Kolkata"],
    ]),
    ("Nepal Standard Time", &[&["Kathmandu", "nepal"]]),
    ("Bangladesh Standard Time", &[&["Dhaka", "bangladesh"]]),
    ("SE Asia Standard Time", &[
        &["Bangkok", "thailand"],
        &["Hanoi", "vietnam"],
        &["Ho Chi Minh City", "saigon"],
        &["Jakarta"],
    ]),
    ("China Standard Time", &[&["Beijing", "china"], &["Shanghai"], &["Hong Kong"]]),
    ("Singapore Standard Time", &[&["Singapore"], &["Kuala Lumpur", "malaysia"], &["Manila", "philippines"]]),
    ("Taipei Standard Time", &[&["Taipei", "taiwan"]]),
    ("W. Australia Standard Time", &[&["Perth"]]),
    ("Tokyo Standard Time", &[&["Tokyo", "japan"], &["Osaka"]]),
    ("Korea Standard Time", &[&["Seoul", "korea", "south korea"]]),
    ("Cen. Australia Standard Time", &[&["Adelaide"]]),
    ("E. Australia Standard Time", &[&["Brisbane"]]),
    ("AUS Eastern Standard Time", &[&["Sydney"], &["Melbourne"], &["Canberra"]]),
    ("New Zealand Standard Time", &[&["Auckland", "new zealand"], &["Wellington"]]),
];

/// The Windows time zones a [`Clock`] must know.
pub fn zone_keys() -> impl Iterator<Item = &'static str> {
    PLACES.iter().map(|(key, _)| *key)
}

fn here() -> Place {
    Place { name: String::new(), zone: Zone::Here }
}

fn lookup(phrase: &str) -> Option<Place> {
    let phrase = phrase.to_lowercase();
    if let Some((name, minutes)) = ABBREVIATIONS.iter().find(|(name, _)| name.eq_ignore_ascii_case(&phrase)) {
        return Some(Place { name: (*name).to_owned(), zone: Zone::Fixed(*minutes) });
    }
    if let Some(minutes) = utc_offset(&phrase) {
        return Some(Place { name: utc_name(minutes), zone: Zone::Fixed(minutes) });
    }
    PLACES.iter().find_map(|(key, places)| {
        let names = places.iter().find(|names| names.iter().any(|name| name.to_lowercase() == phrase))?;
        Some(Place { name: (*names.first()?).to_owned(), zone: Zone::Windows(key) })
    })
}

/// `utc+2`, `gmt-3`, `utc+5:30` in minutes.
fn utc_offset(phrase: &str) -> Option<i64> {
    let rest = phrase.strip_prefix("utc").or_else(|| phrase.strip_prefix("gmt"))?;
    let (sign, rest) = match rest.strip_prefix('+') {
        Some(rest) => (1, rest),
        None => (-1, rest.strip_prefix(['-', '\u{2212}'])?),
    };
    let (hours, minutes) = rest.split_once(':').unwrap_or((rest, "0"));
    let number = |text: &str| {
        (matches!(text.len(), 1 | 2) && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse::<i64>().ok())?
    };
    let (hours, minutes) = (number(hours)?, number(minutes)?);
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 60 + minutes))
}

fn utc_name(offset: i64) -> String {
    let sign = if offset < 0 { '\u{2212}' } else { '+' };
    let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
    if minutes == 0 { format!("UTC{sign}{hours}") } else { format!("UTC{sign}{hours}:{minutes:02}") }
}

struct Query {
    /// Minutes after midnight; `None` is now.
    time: Option<i64>,
    from: Place,
    to: Place,
}

fn parse(query: &str) -> Option<Query> {
    let lower = query.trim().to_lowercase();
    if let Some((time, rest)) = time_of_day(&lower) {
        let words: Vec<&str> = rest.split_whitespace().collect();
        let (from, to) = match words.first()? {
            // "3pm in Tokyo": 3 pm here.
            first if words.len() > 1 && is_connector(first) => (here(), target(&words, lookup)?),
            _ => {
                let (from, to) = source_and_target(&words, lookup)?;
                (from, to.unwrap_or_else(here))
            }
        };
        return Some(Query { time: Some(time), from, to });
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let to = match words.as_slice() {
        ["time" | "now", rest @ ..] if !rest.is_empty() => target(rest, lookup)?,
        [place @ .., "time"] if !place.is_empty() => lookup(&place.join(" "))?,
        _ => return None,
    };
    Some(Query { time: None, from: here(), to })
}

/// `15:00 london` → (900, " london"); `3pm`, `3:30 pm` too.
fn time_of_day(text: &str) -> Option<(i64, &str)> {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let length = digits(text);
    if !matches!(length, 1 | 2) {
        return None;
    }
    let mut hours: i64 = text[..length].parse().ok()?;
    let mut rest = &text[length..];
    let mut minutes = None;
    if let Some(after) = rest.strip_prefix(':') {
        if digits(after) != 2 {
            return None;
        }
        minutes = Some(after[..2].parse::<i64>().ok()?);
        rest = &after[2..];
    }
    let half = rest.trim_start();
    let afternoon = match half.get(..2) {
        Some("am") => Some(false),
        Some("pm") => Some(true),
        _ => None,
    }
    .filter(|_| !half[2..].starts_with(char::is_alphanumeric));
    if let Some(afternoon) = afternoon {
        if !(1..=12).contains(&hours) {
            return None;
        }
        hours = hours % 12 + if afternoon { 12 } else { 0 };
        rest = &half[2..];
    } else if minutes.is_none() {
        // A lone number is no time of day.
        return None;
    }
    let minutes = minutes.unwrap_or(0);
    (hours < 24 && minutes < 60).then_some((hours * 60 + minutes, rest))
}

pub fn convert(query: &str, clock: &Clock) -> Option<Conversion> {
    let Query { time, from, to } = parse(query)?;
    let offset = |place: &Place, utc: i64| match place.zone {
        Zone::Here => (clock.offset)(None, utc),
        Zone::Windows(key) => (clock.offset)(Some(key), utc),
        Zone::Fixed(minutes) => Some(minutes),
    };
    if from == to {
        return None;
    }
    let mut utc = clock.now;
    let from_now = offset(&from, utc)?;
    if let Some(time) = time {
        // Today in the source zone. The offset at that time may differ from the one now.
        let local = (clock.now + from_now).div_euclid(DAY) * DAY + time;
        utc = local - from_now;
        utc = local - offset(&from, utc)?;
    }
    let (from_offset, to_offset) = (offset(&from, utc)?, offset(&to, utc)?);
    let source = utc + from_offset;
    let result = utc + to_offset;
    let day = match result.div_euclid(DAY) - source.div_euclid(DAY) {
        0 => "",
        1.. => "next day",
        _ => "previous day",
    };
    let (source, result) = (time_text(source, clock.twelve_hour), time_text(result, clock.twelve_hour));
    let here_or = |place: &Place| if place.zone == Zone::Here { "here".to_owned() } else { place.name.clone() };
    let comma = if day.is_empty() { "" } else { ", " };
    Some(Conversion {
        answer: format!("{result} {day}").trim_end().to_owned(),
        copy: result.clone(),
        line: format!("{source} {} = {result} {}{comma}{day}", here_or(&from), here_or(&to)),
        detail: describe(&from, from_offset, &to, to_offset),
        swapped: match (&from.zone, &to.zone) {
            (Zone::Here, _) => format!("{source} {}", to.name),
            (_, Zone::Here) => format!("{source} to {}", from.name),
            _ => format!("{source} {} to {}", to.name, from.name),
        },
    })
}

/// The time of day of a local moment (in minutes): `15:00` or `3:00 PM`.
pub fn time_text(local: i64, twelve_hour: bool) -> String {
    let time = local.rem_euclid(DAY);
    let (hours, minutes) = (time / 60, time % 60);
    if twelve_hour {
        let half = if hours < 12 { "AM" } else { "PM" };
        format!("{}:{minutes:02} {half}", (hours + 11) % 12 + 1)
    } else {
        format!("{hours}:{minutes:02}")
    }
}

/// `Tokyo is 8 hours ahead of you (UTC+9)`. The place described is never "you".
fn describe(from: &Place, from_offset: i64, to: &Place, to_offset: i64) -> String {
    let (place, offset, other, other_offset) = if to.zone == Zone::Here {
        (from, from_offset, to, to_offset)
    } else {
        (to, to_offset, from, from_offset)
    };
    let other = if other.zone == Zone::Here { "you" } else { &other.name };
    let utc = utc_name(offset);
    // "UTC+2 is … (UTC+2)" would say it twice.
    let suffix = if place.name == utc { String::new() } else { format!(" ({utc})") };
    let difference = offset - other_offset;
    if difference == 0 {
        return format!("{} has the same time as {other}{suffix}", place.name);
    }
    let (hours, minutes) = (difference.abs() / 60, difference.abs() % 60);
    let mut length = Vec::new();
    if hours > 0 {
        length.push(format!("{hours} hour{}", if hours == 1 { "" } else { "s" }));
    }
    if minutes > 0 {
        length.push(format!("{minutes} minutes"));
    }
    let direction = if difference > 0 { "ahead of" } else { "behind" };
    format!("{} is {} {direction} {other}{suffix}", place.name, length.join(" "))
}

/// Every name in the tables, for the tests.
#[cfg(test)]
pub(crate) fn all_names() -> Vec<&'static str> {
    let places = PLACES.iter().flat_map(|(_, places)| places.iter().flat_map(|names| names.iter().copied()));
    places.chain(ABBREVIATIONS.iter().map(|(name, _)| *name)).collect()
}

#[cfg(test)]
pub(crate) fn shown_name(phrase: &str) -> Option<String> {
    lookup(phrase).map(|place| place.name)
}
