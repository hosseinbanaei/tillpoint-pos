use crate::auth::{Ctx, NewUser, create_user, load_ctx};
use crate::catalog::{ProductIn, VariantIn, save_product};
use crate::db::open_memory;
use crate::util::set_setting;
use rusqlite::Connection;

pub struct Fixture {
    pub conn: Connection,
    pub admin: Ctx,
    pub cashier: Ctx,
    pub tea: i64,
    pub cake: i64,
}

pub fn user(conn: &Connection, name: &str, role: &str) -> Ctx {
    let id = create_user(
        conn,
        None,
        &NewUser {
            username: name.into(),
            display_name: name.into(),
            role: role.into(),
            password: "correct-horse".into(),
        },
    )
    .unwrap();
    load_ctx(conn, id).unwrap()
}

#[allow(clippy::too_many_arguments)]
pub fn variant(
    conn: &Connection,
    ctx: &Ctx,
    name: &str,
    sku: &str,
    price: i64,
    cost: Option<i64>,
    stock: i64,
    tax_bp: i64,
) -> i64 {
    let tax = crate::catalog::save_tax(
        conn,
        ctx,
        &crate::catalog::TaxIn { id: None, name: format!("{name} tax"), rate_bp: tax_bp, active: None },
    )
    .unwrap();
    let pid = save_product(
        conn,
        ctx,
        &ProductIn {
            id: None,
            name: name.into(),
            category_id: None,
            tax_rate_id: Some(tax),
            supplier_id: None,
            active: None,
            variants: vec![VariantIn {
                id: None,
                label: String::new(),
                sku: sku.into(),
                barcode: None,
                price_cents: price,
                cost_cents: cost,
                reorder_level: 2,
                active: None,
                initial_stock: stock,
            }],
        },
    )
    .unwrap();
    conn.query_row("SELECT id FROM variants WHERE product_id = ?", [pid], |r| r.get(0)).unwrap()
}

/// Empty store with two users, a 10% taxed tea (cost known) and a 0% cake (no cost).
pub fn fixture() -> Fixture {
    let conn = open_memory().unwrap();
    set_setting(&conn, "device_id", "abcd1234").unwrap();
    let admin = user(&conn, "boss", "admin");
    let cashier = user(&conn, "cara", "cashier");
    let tea = variant(&conn, &admin, "Tea", "TEA", 1000, Some(400), 10, 1000);
    let cake = variant(&conn, &admin, "Cake", "CAKE", 333, None, 5, 0);
    Fixture { conn, admin, cashier, tea, cake }
}
