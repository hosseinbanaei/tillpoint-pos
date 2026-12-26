use crate::error::{Result, invalid};

/// Trims and validates a scanned or typed code. Numeric EAN-8, UPC-A and EAN-13
/// codes must carry a correct check digit; other codes are accepted as-is.
pub fn normalize(code: &str) -> Result<String> {
    let c = code.trim();
    if c.len() < 3 || c.len() > 32 || !c.chars().all(|ch| ch.is_ascii_alphanumeric() || "-._".contains(ch)) {
        return invalid("barcode must be 3-32 letters, digits, '-', '.' or '_'");
    }
    if c.chars().all(|ch| ch.is_ascii_digit()) && matches!(c.len(), 8 | 12 | 13) && !check_digit_ok(c) {
        return invalid("barcode check digit is wrong");
    }
    Ok(c.to_string())
}

/// GS1 check digit for EAN-8, UPC-A and EAN-13.
pub fn check_digit_ok(code: &str) -> bool {
    let digits: Vec<u32> = code.chars().filter_map(|c| c.to_digit(10)).collect();
    let Some((last, body)) = digits.split_last() else { return false };
    let sum: u32 = body.iter().rev().enumerate().map(|(i, d)| if i % 2 == 0 { d * 3 } else { *d }).sum();
    (10 - sum % 10) % 10 == *last
}

pub fn with_check_digit(body: &str) -> String {
    let sum: u32 = body
        .chars()
        .filter_map(|c| c.to_digit(10))
        .rev()
        .enumerate()
        .map(|(i, d)| if i % 2 == 0 { d * 3 } else { d })
        .sum();
    format!("{body}{}", (10 - sum % 10) % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_check_digits() {
        assert!(check_digit_ok("4006381333931"));
        assert!(check_digit_ok("036000291452"));
        assert!(check_digit_ok("96385074"));
        assert!(!check_digit_ok("4006381333932"));
        assert!(normalize(" 4006381333931 ").is_ok());
        assert!(normalize("4006381333932").is_err());
        assert!(normalize("SHELF-12").is_ok());
        assert!(normalize("a b").is_err());
    }

    #[test]
    fn generates_valid_codes() {
        assert_eq!(with_check_digit("400638133393"), "4006381333931");
    }
}
