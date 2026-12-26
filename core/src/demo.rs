//! Demo dataset: a small café and shop with two weeks of sales history.
use crate::auth::Ctx;
use crate::auth::{NewUser, create_user, load_ctx};
use crate::barcode::with_check_digit;
use crate::catalog::{
    CategoryIn, ProductIn, SupplierIn, TaxIn, VariantIn, save_category, save_product, save_supplier, save_tax,
};
use crate::error::Result;
use crate::inventory::{PoIn, PoLineIn, create_po};
use crate::sales::{CartIn, CheckoutIn, Discount, LineIn, PaymentIn, ReturnIn, ReturnLineIn, checkout, quote, refund};
use crate::shifts;
use crate::util::set_setting;
use chrono::{Duration, Local, NaiveTime, TimeZone, Utc};
use rusqlite::{Connection, params};

pub const DEMO_PASSWORD: &str = "tillpoint-demo";

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

// (category, name, tax 0=standard 1=zero, supplier, [(label, price, cost)], stock, reorder)
type Item = (usize, &'static str, usize, usize, &'static [(&'static str, i64, i64)], i64, i64);
const ITEMS: &[Item] = &[
    (0, "Espresso beans 250g", 0, 0, &[("", 1250, 620)], 60, 12),
    (0, "Espresso beans 1kg", 0, 0, &[("", 3800, 2100)], 24, 6),
    (0, "Filter coffee 250g", 0, 0, &[("", 1150, 560)], 40, 10),
    (0, "Cold brew bottle", 0, 0, &[("330ml", 480, 190)], 36, 12),
    (1, "Sencha green tea", 0, 1, &[("100g", 950, 430)], 30, 8),
    (1, "Earl Grey", 0, 1, &[("100g", 880, 390)], 30, 8),
    (1, "Chamomile sachets", 0, 1, &[("20 pack", 640, 270)], 25, 8),
    (2, "Butter croissant", 0, 2, &[("", 320, 110)], 90, 20),
    (2, "Pain au chocolat", 0, 2, &[("", 360, 130)], 70, 20),
    (2, "Sourdough loaf", 1, 2, &[("Whole", 650, 240), ("Half", 360, 130)], 30, 10),
    (2, "Blueberry muffin", 0, 2, &[("", 340, 120)], 60, 15),
    (2, "Cinnamon roll", 0, 2, &[("", 380, 140)], 14, 12),
    (3, "Flat white", 0, 0, &[("Small", 320, 70), ("Medium", 380, 85), ("Large", 440, 100)], 900, 0),
    (3, "Sparkling water", 0, 1, &[("500ml", 220, 80)], 120, 24),
    (3, "Orange juice", 0, 1, &[("330ml", 350, 150)], 72, 18),
    (3, "Ginger kombucha", 0, 1, &[("330ml", 420, 190)], 48, 12),
    (4, "Oat milk", 1, 1, &[("1L", 260, 140)], 8, 12),
    (4, "Raw honey", 1, 1, &[("350g", 890, 480)], 28, 6),
    (4, "Dark chocolate 85%", 0, 1, &[("100g", 370, 160)], 55, 12),
    (4, "Salted almonds", 0, 1, &[("200g", 690, 340)], 33, 8),
    (4, "Granola", 0, 1, &[("400g", 780, 360)], 26, 8),
    (4, "Olive oil", 1, 1, &[("500ml", 1290, 700)], 18, 6),
    (5, "Ceramic mug", 0, 0, &[("White", 1400, 560), ("Black", 1400, 560)], 26, 6),
    (5, "Reusable cup", 0, 0, &[("350ml", 1800, 760), ("470ml", 2100, 880)], 20, 5),
    (5, "Pour-over dripper", 0, 0, &[("", 2900, 1300)], 12, 4),
    (5, "Paper filters", 0, 0, &[("100 pack", 590, 240)], 40, 10),
];

fn at(day_offset: i64, hour: u32, minute: u32) -> String {
    let date = Local::now().date_naive() - Duration::days(day_offset);
    let naive = date.and_time(NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or_default());
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn attempt(conn: &Connection, f: impl FnOnce() -> Result<i64>) -> Option<i64> {
    conn.execute_batch("SAVEPOINT demo_step").ok()?;
    match f() {
        Ok(v) => {
            conn.execute_batch("RELEASE demo_step").ok()?;
            Some(v)
        }
        Err(_) => {
            conn.execute_batch("ROLLBACK TO demo_step; RELEASE demo_step").ok()?;
            None
        }
    }
}

/// Populates an empty database. `admin` is the setup administrator.
pub fn seed(conn: &Connection, admin: &Ctx) -> Result<()> {
    let mut ids = Vec::new();
    for (name, color) in [
        ("Coffee", "#8a5a3c"),
        ("Tea", "#5f8a5c"),
        ("Bakery", "#d19a4a"),
        ("Drinks", "#4a8fb0"),
        ("Grocery", "#a8576b"),
        ("Home", "#6d6a8f"),
    ] {
        ids.push(save_category(conn, admin, &CategoryIn { id: None, name: name.into(), color: Some(color.into()) })?);
    }
    let taxes = [
        save_tax(conn, admin, &TaxIn { id: None, name: "Standard 8%".into(), rate_bp: 800, active: None })?,
        save_tax(conn, admin, &TaxIn { id: None, name: "Zero rated".into(), rate_bp: 0, active: None })?,
    ];
    let mut suppliers = Vec::new();
    for (n, c, p) in [
        ("Northside Roasters", "Ines Carvalho", "+1 555 0101"),
        ("Greenfield Wholesale", "Tom Okafor", "+1 555 0102"),
        ("Daily Bake Co.", "Lena Fischer", "+1 555 0103"),
    ] {
        suppliers.push(save_supplier(
            conn,
            admin,
            &SupplierIn {
                id: None,
                name: n.into(),
                contact: c.into(),
                phone: p.into(),
                email: String::new(),
                notes: String::new(),
                active: None,
            },
        )?);
    }
    let mut serial = 0;
    for (ci, name, tax, sup, variants, stock, reorder) in ITEMS {
        let vs = variants
            .iter()
            .map(|(label, price, cost)| {
                serial += 1;
                VariantIn {
                    id: None,
                    label: (*label).into(),
                    sku: format!("TP-{serial:03}"),
                    barcode: Some(with_check_digit(&format!("590{serial:09}"))),
                    price_cents: *price,
                    cost_cents: Some(*cost),
                    reorder_level: *reorder,
                    // Most items start well stocked; the few already near their reorder level stay low on purpose.
                    active: None,
                    initial_stock: if *stock * 2 <= *reorder * 3 { *stock } else { *stock * 2 },
                }
            })
            .collect();
        save_product(
            conn,
            admin,
            &ProductIn {
                id: None,
                name: (*name).into(),
                category_id: Some(ids[*ci]),
                tax_rate_id: Some(taxes[*tax]),
                supplier_id: Some(suppliers[*sup]),
                active: None,
                variants: vs,
            },
        )?;
    }
    let mara = create_user(
        conn,
        Some(admin),
        &NewUser {
            username: "mara".into(),
            display_name: "Mara Lind".into(),
            role: "manager".into(),
            password: DEMO_PASSWORD.into(),
        },
    )?;
    let sam = create_user(
        conn,
        Some(admin),
        &NewUser {
            username: "sam".into(),
            display_name: "Sam Rivera".into(),
            role: "cashier".into(),
            password: DEMO_PASSWORD.into(),
        },
    )?;
    let (mara, sam) = (load_ctx(conn, mara)?, load_ctx(conn, sam)?);

    let variants: Vec<i64> = conn
        .prepare("SELECT id FROM variants ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    let mut rng = Rng(42);
    for day in (0..14).rev() {
        let cashier = if day % 4 == 3 { &mara } else { &sam };
        let shift = shifts::open(conn, cashier, 15_000)?;
        conn.execute("UPDATE shifts SET opened_at = ? WHERE id = ?", params![at(day, 7, 45), shift])?;
        let count = if day == 0 { 6 } else { 9 + rng.next(14) as i64 };
        let mut first_sale = None;
        for i in 0..count {
            let lines: Vec<LineIn> = (0..1 + rng.next(3))
                .map(|_| LineIn {
                    variant_id: variants[rng.next(variants.len() as u64) as usize],
                    qty: 1 + rng.next(2) as i64,
                    discount: (rng.next(20) == 0).then_some(Discount::Percent { bp: 1000 }),
                })
                .collect();
            let cart = CartIn { lines, order_discount: None };
            let Ok(q) = quote(conn, &cart) else { continue };
            let payments = match rng.next(4) {
                0 | 1 => vec![PaymentIn {
                    method: "cash".into(),
                    amount_cents: (q.total_cents / 500 + 1) * 500,
                    reference: String::new(),
                }],
                2 => vec![PaymentIn {
                    method: "card".into(),
                    amount_cents: q.total_cents,
                    reference: format!("AUTH{:04}", rng.next(10_000)),
                }],
                _ => vec![PaymentIn { method: "cash".into(), amount_cents: q.total_cents, reference: String::new() }],
            };
            let when = if day == 0 {
                (Utc::now() - Duration::minutes(10 + (count - i) * 3)).format("%Y-%m-%dT%H:%M:%SZ").to_string()
            } else {
                at(day, 8 + (i as u32 * 11 / count as u32), (i as u32 * 7) % 60)
            };
            if let Some(sale) =
                attempt(conn, || checkout(conn, cashier, &CheckoutIn { cart, payments, note: String::new() }))
            {
                conn.execute("UPDATE sales SET created_at = ?1 WHERE id = ?2", params![when, sale])?;
                conn.execute(
                    "UPDATE stock_movements SET created_at = ?1 WHERE ref_type = 'sale' AND ref_id = ?2",
                    params![when, sale],
                )?;
                first_sale.get_or_insert(sale);
            }
        }
        if day % 5 == 2
            && let Some(sale) = first_sale
        {
            let line: Option<i64> = conn
                .query_row("SELECT id FROM sale_lines WHERE sale_id = ? AND returned_qty = 0 LIMIT 1", [sale], |r| {
                    r.get(0)
                })
                .ok();
            if let Some(line) = line {
                let input = ReturnIn {
                    sale_id: sale,
                    lines: vec![ReturnLineIn { sale_line_id: line, qty: 1 }],
                    method: "cash".into(),
                    reason: "Customer changed their mind".into(),
                    restock: true,
                };
                if let Some(rid) = attempt(conn, || refund(conn, &mara, &input)) {
                    conn.execute("UPDATE returns SET created_at = ? WHERE id = ?", params![at(day, 16, 20), rid])?;
                }
            }
        }
        if day == 3 {
            shifts::cash_move(conn, &mara, "out", 2_000, "Milk run")?;
        }
        let expected = shifts::totals(conn, shift)?.expected_cash_cents;
        shifts::close(conn, cashier, expected, "")?;
        conn.execute(
            "UPDATE shifts SET closed_at = ? WHERE id = ?",
            params![
                if day == 0 {
                    (Utc::now() - Duration::minutes(5)).format("%Y-%m-%dT%H:%M:%SZ").to_string()
                } else {
                    at(day, 18, 5)
                },
                shift
            ],
        )?;
    }
    let low: Vec<i64> = conn
        .prepare("SELECT id FROM variants WHERE stock <= reorder_level ORDER BY id LIMIT 3")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    if !low.is_empty() {
        create_po(
            conn,
            &mara,
            &PoIn {
                supplier_id: suppliers[2],
                note: "Weekly restock".into(),
                lines: low.iter().map(|v| PoLineIn { variant_id: *v, qty: 40, unit_cost_cents: 100 }).collect(),
            },
        )?;
    }
    set_setting(conn, "demo_loaded", "1")?;
    conn.execute("DELETE FROM audit_log WHERE action = 'login'", [])?;
    Ok(())
}
