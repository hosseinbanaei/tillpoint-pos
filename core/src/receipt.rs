use crate::sales::SaleDetail;
use chrono::{DateTime, Local};

pub struct Store {
    pub name: String,
    pub address: String,
    pub footer: String,
    pub symbol: String,
    pub width: usize,
}

pub fn money(cents: i64, symbol: &str) -> String {
    let abs = cents.abs();
    format!("{}{symbol}{}.{:02}", if cents < 0 { "-" } else { "" }, abs / 100, abs % 100)
}

fn center(s: &str, w: usize) -> String {
    let n = s.chars().count();
    format!("{}{s}", " ".repeat(w.saturating_sub(n) / 2))
}

fn row(left: &str, right: &str, w: usize) -> String {
    let (l, r) = (left.chars().count(), right.chars().count());
    if l + r + 1 > w {
        let keep = w.saturating_sub(r + 1);
        return format!("{} {right}", left.chars().take(keep).collect::<String>());
    }
    format!("{left}{}{right}", " ".repeat(w - l - r))
}

fn local_time(utc: &str) -> String {
    DateTime::parse_from_rfc3339(utc)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|_| utc.to_string())
}

pub fn render(s: &SaleDetail, store: &Store, duplicate: bool) -> String {
    let w = store.width.clamp(24, 64);
    let m = |c: i64| money(c, &store.symbol);
    let rule = "-".repeat(w);
    let mut out = vec![center(&store.name, w)];
    out.extend(store.address.lines().map(|l| center(l, w)));
    out.push(rule.clone());
    out.push(row("Receipt", &s.receipt_no, w));
    out.push(row("Date", &local_time(&s.created_at), w));
    out.push(row("Cashier", &s.cashier, w));
    if duplicate {
        out.push(center("*** DUPLICATE COPY ***", w));
    }
    out.push(rule.clone());
    for l in &s.lines {
        out.push(row(&format!("{} x {}", l.qty, l.name), &m(l.total_cents), w));
        let mut detail = format!("  @ {}", m(l.unit_price_cents));
        if l.discount_cents > 0 {
            detail.push_str(&format!("  disc -{}", m(l.discount_cents)));
        }
        out.push(detail);
    }
    out.push(rule.clone());
    out.push(row("Subtotal", &m(s.subtotal_cents), w));
    if s.discount_cents > 0 {
        out.push(row("Discount", &format!("-{}", m(s.discount_cents)), w));
    }
    out.push(row(if s.tax_inclusive { "Tax (included)" } else { "Tax" }, &m(s.tax_cents), w));
    out.push(row("TOTAL", &m(s.total_cents), w));
    out.push(rule.clone());
    for p in &s.payments {
        let label = match p.method.as_str() {
            "cash" => "Cash".to_string(),
            "card" => "Card".to_string(),
            other => other.to_string(),
        };
        out.push(row(&label, &m(p.amount_cents), w));
        if p.change_cents > 0 {
            out.push(row("  Tendered", &m(p.tendered_cents), w));
            out.push(row("  Change", &m(p.change_cents), w));
        }
        if !p.reference.is_empty() {
            out.push(format!("  Ref {}", p.reference));
        }
    }
    for r in &s.refunds {
        out.push(row(&format!("Refund ({})", r.method), &format!("-{}", m(r.refund_cents)), w));
    }
    out.push(rule);
    out.extend(store.footer.lines().map(|l| center(l, w)));
    out.join("\n") + "\n"
}

/// ESC/POS byte stream for thermal printers: init, text, feed, partial cut and an
/// optional drawer pulse. Non-ASCII characters are replaced because printer code
/// pages vary.
pub fn escpos(text: &str, kick_drawer: bool) -> Vec<u8> {
    let mut out = vec![0x1b, b'@'];
    out.extend(text.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }));
    out.extend([b'\n', b'\n', b'\n', 0x1d, b'V', 66, 0]);
    if kick_drawer {
        out.extend(drawer_pulse());
    }
    out
}

pub fn drawer_pulse() -> Vec<u8> {
    vec![0x1b, b'p', 0, 25, 250]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sales::{PaymentOut, SaleLineOut};

    fn sale() -> SaleDetail {
        SaleDetail {
            id: 1,
            receipt_no: "AB12-000001".into(),
            created_at: "2026-01-02T10:00:00Z".into(),
            cashier: "Sam".into(),
            note: String::new(),
            subtotal_cents: 600,
            discount_cents: 100,
            tax_cents: 40,
            total_cents: 540,
            tax_inclusive: false,
            lines: vec![SaleLineOut {
                id: 1,
                name: "Flat white".into(),
                sku: "FW".into(),
                qty: 2,
                returned_qty: 0,
                unit_price_cents: 300,
                discount_cents: 100,
                tax_rate_bp: 800,
                tax_cents: 40,
                total_cents: 540,
            }],
            payments: vec![PaymentOut {
                method: "cash".into(),
                amount_cents: 540,
                tendered_cents: 1000,
                change_cents: 460,
                reference: String::new(),
            }],
            refunds: vec![],
        }
    }

    #[test]
    fn renders_fixed_width_receipt() {
        let store = Store {
            name: "Test Cafe".into(),
            address: String::new(),
            footer: "Thanks".into(),
            symbol: "$".into(),
            width: 42,
        };
        let text = render(&sale(), &store, true);
        assert!(
            text.contains("2 x Flat white")
                && text.contains("$5.40")
                && text.contains("Change")
                && text.contains("DUPLICATE COPY")
        );
        assert!(text.lines().all(|l| l.chars().count() <= 42), "{text}");
    }

    #[test]
    fn escpos_frames_text() {
        let b = escpos("hé", true);
        assert_eq!(&b[..2], &[0x1b, b'@']);
        assert!(b.windows(4).any(|w| w == [0x1d, b'V', 66, 0]));
        assert!(b.ends_with(&drawer_pulse()));
        assert!(b.contains(&b'?'));
    }

    #[test]
    fn formats_money() {
        assert_eq!(money(-5, "$"), "-$0.05");
        assert_eq!(money(123456, "€"), "€1234.56");
    }
}
