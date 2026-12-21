//! Text normalisation shared by names, keywords and queries.

/// One character lower-cased and stripped of its diacritics, so "malovani"
/// finds "Malování". Characters without a plain-Latin form are kept as they are.
fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'č' | 'ç' | 'ć' | 'ĉ' | 'ċ' => 'c',
        'ď' | 'đ' => 'd',
        'é' | 'è' | 'ê' | 'ë' | 'ě' | 'ē' | 'ė' | 'ę' => 'e',
        'ğ' | 'ģ' => 'g',
        'í' | 'ì' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
        'ķ' => 'k',
        'ľ' | 'ĺ' | 'ł' | 'ļ' => 'l',
        'ň' | 'ñ' | 'ń' | 'ņ' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' | 'ŕ' => 'r',
        'š' | 'ś' | 'ş' | 'ș' | 'ß' => 's',
        'ť' | 'ţ' | 'ț' => 't',
        'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ū' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        other => other,
    }
}

/// Lower case, no diacritics, every run of punctuation or spaces turned into one
/// space, no leading or trailing space: "Wi‑Fi & VPN" → "wi fi vpn".
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push(fold_char(c));
        } else {
            pending_space = true;
        }
    }
    out
}

/// A name prepared for matching.
#[derive(Clone, Debug, Default)]
pub(crate) struct Folded {
    /// [`fold`]ed text.
    pub text: String,
    /// Letters and digits only: "wifi" for "Wi-Fi".
    pub compact: String,
    /// Words, split at spaces and punctuation and inside camel case ("OneDrive").
    pub words: Vec<String>,
    /// First letter of every word: "vsc" for "Visual Studio Code".
    pub initials: String,
}

impl Folded {
    pub(crate) fn new(text: &str) -> Self {
        let mut words: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut previous: Option<char> = None;
        for c in text.chars() {
            if !c.is_alphanumeric() {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
                previous = None;
                continue;
            }
            // An upper-case letter after a lower-case one starts a word:
            // "OneDrive" → "one", "drive".
            let camel = previous.is_some_and(|p| p.is_lowercase() && c.is_uppercase());
            if camel && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            current.push(fold_char(c));
            previous = Some(c);
        }
        if !current.is_empty() {
            words.push(current);
        }
        let initials = words.iter().filter_map(|w| w.chars().next()).collect();
        let compact = words.concat();
        Self { text: fold(text), compact, words, initials }
    }
}

/// Damerau–Levenshtein distance (optimal string alignment) of two short words,
/// or `None` as soon as it must exceed `limit`.
pub(crate) fn distance_within(a: &[char], b: &[char], limit: usize) -> Option<usize> {
    // Names and queries are short; longer words simply get no typo matching.
    const MAX: usize = 48;
    if a.len().abs_diff(b.len()) > limit || a.len() > MAX || b.len() > MAX {
        return None;
    }
    let mut rows = [[0usize; MAX + 1]; 3];
    let (mut before, mut previous, mut current) = (0, 1, 2);
    for (j, cell) in rows[previous][..=b.len()].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        rows[current][0] = i;
        let mut row_min = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut value =
                (rows[previous][j] + 1).min(rows[current][j - 1] + 1).min(rows[previous][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                value = value.min(rows[before][j - 2] + 1);
            }
            rows[current][j] = value;
            row_min = row_min.min(value);
        }
        if row_min > limit {
            return None;
        }
        (before, previous, current) = (previous, current, before);
    }
    let result = rows[previous][b.len()];
    (result <= limit).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_removes_diacritics_and_punctuation() {
        assert_eq!(fold("Poznámkový blok"), "poznamkovy blok");
        assert_eq!(fold("Výstřižky ŽŮŘ"), "vystrizky zur");
        assert_eq!(fold("  Wi\u{2011}Fi & VPN "), "wi fi vpn");
    }

    #[test]
    fn words_split_at_camel_case() {
        let f = Folded::new("Microsoft OneDrive");
        assert_eq!(f.words, ["microsoft", "one", "drive"]);
        assert_eq!(f.initials, "mod");
        assert_eq!(Folded::new("Wi-Fi").compact, "wifi");
        assert_eq!(Folded::new("qBittorrent").words, ["q", "bittorrent"]);
    }

    #[test]
    fn distance_counts_one_typo_and_transpositions() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(distance_within(&c("termnal"), &c("terminal"), 1), Some(1));
        assert_eq!(distance_within(&c("temrinal"), &c("terminal"), 1), Some(1));
        assert_eq!(distance_within(&c("trmnal"), &c("terminal"), 1), None);
        assert_eq!(distance_within(&c("same"), &c("same"), 0), Some(0));
    }
}
