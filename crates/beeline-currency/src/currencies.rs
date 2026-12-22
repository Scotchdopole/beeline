//! The currencies Beeline converts: those the European Central Bank publishes
//! reference rates for (and so Frankfurter serves), plus the euro itself.

#[derive(Debug, PartialEq, Eq)]
pub struct Currency {
    /// ISO 4217 code, upper case.
    pub code: &'static str,
    /// Digits after the decimal point in amounts (ISO 4217 minor units).
    pub decimals: u32,
}

const fn c(code: &'static str, decimals: u32) -> Currency {
    Currency { code, decimals }
}

pub const CURRENCIES: &[Currency] = &[
    c("AUD", 2),
    c("BRL", 2),
    c("CAD", 2),
    c("CHF", 2),
    c("CNY", 2),
    c("CZK", 2),
    c("DKK", 2),
    c("EUR", 2),
    c("GBP", 2),
    c("HKD", 2),
    c("HUF", 2),
    c("IDR", 2),
    c("ILS", 2),
    c("INR", 2),
    c("ISK", 0),
    c("JPY", 0),
    c("KRW", 0),
    c("MXN", 2),
    c("MYR", 2),
    c("NOK", 2),
    c("NZD", 2),
    c("PHP", 2),
    c("PLN", 2),
    c("RON", 2),
    c("SEK", 2),
    c("SGD", 2),
    c("THB", 2),
    c("TRY", 2),
    c("USD", 2),
    c("ZAR", 2),
];

/// Symbols (lower case) that name one currency unambiguously, with the plain-letter
/// spellings people type for Kč and zł. `kr` is left out:
/// it is the Swedish, Norwegian, Danish and Icelandic krona alike.
const SYMBOLS: &[(&str, &str)] = &[
    ("€", "EUR"),
    ("$", "USD"),
    ("£", "GBP"),
    ("¥", "JPY"),
    ("₹", "INR"),
    ("₩", "KRW"),
    ("₺", "TRY"),
    ("₪", "ILS"),
    ("₱", "PHP"),
    ("r$", "BRL"),
    ("kč", "CZK"),
    ("kc", "CZK"),
    ("zł", "PLN"),
    ("zl", "PLN"),
    ("ft", "HUF"),
    ("lei", "RON"),
];

/// The currency with this ISO code, in any case.
pub fn by_code(code: &str) -> Option<&'static Currency> {
    CURRENCIES.iter().find(|currency| currency.code.eq_ignore_ascii_case(code))
}

/// The currency a code or symbol names (`usd`, `USD`, `$`, `Kč`).
pub fn lookup(word: &str) -> Option<&'static Currency> {
    let lower = word.to_lowercase();
    if let Some((_, code)) = SYMBOLS.iter().find(|(symbol, _)| *symbol == lower) {
        return by_code(code);
    }
    if lower.len() == 3 && lower.bytes().all(|b| b.is_ascii_lowercase()) { by_code(&lower) } else { None }
}

/// Characters that are a currency symbol on their own.
pub fn is_symbol_char(c: char) -> bool {
    matches!(c, '€' | '$' | '£' | '¥' | '₹' | '₩' | '₺' | '₪' | '₱')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        let mut codes = std::collections::HashSet::new();
        for currency in CURRENCIES {
            assert_eq!(currency.code.len(), 3);
            assert!(currency.code.bytes().all(|b| b.is_ascii_uppercase()), "{}", currency.code);
            assert!(codes.insert(currency.code), "duplicate {}", currency.code);
        }
        for (symbol, code) in SYMBOLS {
            assert_eq!(symbol.to_lowercase(), *symbol);
            assert!(by_code(code).is_some(), "{code}");
        }
    }

    #[test]
    fn looks_up_codes_and_symbols() {
        assert_eq!(lookup("czk").map(|c| c.code), Some("CZK"));
        assert_eq!(lookup("Usd").map(|c| c.code), Some("USD"));
        assert_eq!(lookup("$").map(|c| c.code), Some("USD"));
        assert_eq!(lookup("Kč").map(|c| c.code), Some("CZK"));
        assert_eq!(lookup("R$").map(|c| c.code), Some("BRL"));
        assert_eq!(lookup("zl").map(|c| c.code), Some("PLN"));
        assert_eq!(lookup("KC").map(|c| c.code), Some("CZK"));
        assert_eq!(lookup("kr"), None);
        assert_eq!(lookup("abc"), None);
        assert_eq!(lookup("to"), None);
    }
}
