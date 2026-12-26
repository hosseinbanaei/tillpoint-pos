CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE roles (name TEXT PRIMARY KEY);
CREATE TABLE role_permissions (
  role TEXT NOT NULL REFERENCES roles(name) ON DELETE CASCADE,
  permission TEXT NOT NULL,
  PRIMARY KEY (role, permission)
);

CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  username TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (length(username) BETWEEN 3 AND 32),
  display_name TEXT NOT NULL CHECK (length(display_name) > 0),
  role TEXT NOT NULL REFERENCES roles(name),
  password_hash TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1,
  failed_attempts INTEGER NOT NULL DEFAULT 0,
  locked_until TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE categories (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  color TEXT NOT NULL DEFAULT '#c9c2b4'
);

CREATE TABLE tax_rates (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  rate_bp INTEGER NOT NULL CHECK (rate_bp BETWEEN 0 AND 10000),
  active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE suppliers (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  contact TEXT NOT NULL DEFAULT '',
  phone TEXT NOT NULL DEFAULT '',
  email TEXT NOT NULL DEFAULT '',
  notes TEXT NOT NULL DEFAULT '',
  active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE products (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL CHECK (length(name) > 0),
  category_id INTEGER REFERENCES categories(id),
  tax_rate_id INTEGER REFERENCES tax_rates(id),
  supplier_id INTEGER REFERENCES suppliers(id),
  active INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL
);

-- A variant is the sellable, stockable unit. Every product has at least one.
CREATE TABLE variants (
  id INTEGER PRIMARY KEY,
  product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
  label TEXT NOT NULL DEFAULT '',
  sku TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (length(sku) > 0),
  barcode TEXT UNIQUE,
  price_cents INTEGER NOT NULL CHECK (price_cents >= 0),
  cost_cents INTEGER CHECK (cost_cents >= 0),
  stock INTEGER NOT NULL DEFAULT 0,
  reorder_level INTEGER NOT NULL DEFAULT 0 CHECK (reorder_level >= 0),
  active INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX idx_variants_product ON variants(product_id);

CREATE TABLE stock_movements (
  id INTEGER PRIMARY KEY,
  variant_id INTEGER NOT NULL REFERENCES variants(id),
  delta INTEGER NOT NULL CHECK (delta <> 0),
  balance_after INTEGER NOT NULL,
  reason TEXT NOT NULL CHECK (reason IN ('initial','sale','return','purchase','adjustment','damage','correction')),
  ref_type TEXT,
  ref_id INTEGER,
  note TEXT NOT NULL DEFAULT '',
  user_id INTEGER REFERENCES users(id),
  created_at TEXT NOT NULL
);
CREATE INDEX idx_movements_variant ON stock_movements(variant_id, id);

CREATE TABLE purchase_orders (
  id INTEGER PRIMARY KEY,
  supplier_id INTEGER NOT NULL REFERENCES suppliers(id),
  status TEXT NOT NULL CHECK (status IN ('ordered','received','cancelled')) DEFAULT 'ordered',
  note TEXT NOT NULL DEFAULT '',
  created_by INTEGER NOT NULL REFERENCES users(id),
  created_at TEXT NOT NULL,
  received_at TEXT
);
CREATE TABLE purchase_order_lines (
  id INTEGER PRIMARY KEY,
  po_id INTEGER NOT NULL REFERENCES purchase_orders(id) ON DELETE CASCADE,
  variant_id INTEGER NOT NULL REFERENCES variants(id),
  qty INTEGER NOT NULL CHECK (qty > 0),
  unit_cost_cents INTEGER NOT NULL CHECK (unit_cost_cents >= 0),
  received_qty INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_po_lines_po ON purchase_order_lines(po_id);

CREATE TABLE shifts (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  status TEXT NOT NULL CHECK (status IN ('open','closed')) DEFAULT 'open',
  opened_at TEXT NOT NULL,
  opening_cents INTEGER NOT NULL CHECK (opening_cents >= 0),
  closed_at TEXT,
  closed_by INTEGER REFERENCES users(id),
  counted_cents INTEGER,
  expected_cents INTEGER,
  difference_cents INTEGER,
  note TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX idx_one_open_shift ON shifts(status) WHERE status = 'open';

CREATE TABLE cash_movements (
  id INTEGER PRIMARY KEY,
  shift_id INTEGER NOT NULL REFERENCES shifts(id),
  kind TEXT NOT NULL CHECK (kind IN ('in','out')),
  amount_cents INTEGER NOT NULL CHECK (amount_cents > 0),
  reason TEXT NOT NULL CHECK (length(reason) > 0),
  user_id INTEGER NOT NULL REFERENCES users(id),
  created_at TEXT NOT NULL
);
CREATE INDEX idx_cash_shift ON cash_movements(shift_id);

CREATE TABLE sales (
  id INTEGER PRIMARY KEY,
  receipt_no TEXT NOT NULL UNIQUE,
  shift_id INTEGER NOT NULL REFERENCES shifts(id),
  user_id INTEGER NOT NULL REFERENCES users(id),
  created_at TEXT NOT NULL,
  subtotal_cents INTEGER NOT NULL,
  discount_cents INTEGER NOT NULL,
  tax_cents INTEGER NOT NULL,
  total_cents INTEGER NOT NULL,
  tax_inclusive INTEGER NOT NULL,
  note TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_sales_created ON sales(created_at);
CREATE INDEX idx_sales_shift ON sales(shift_id);

CREATE TABLE sale_lines (
  id INTEGER PRIMARY KEY,
  sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE CASCADE,
  variant_id INTEGER NOT NULL REFERENCES variants(id),
  name TEXT NOT NULL,
  sku TEXT NOT NULL,
  qty INTEGER NOT NULL CHECK (qty > 0),
  unit_price_cents INTEGER NOT NULL,
  gross_cents INTEGER NOT NULL,
  discount_cents INTEGER NOT NULL,
  tax_rate_bp INTEGER NOT NULL,
  tax_cents INTEGER NOT NULL,
  total_cents INTEGER NOT NULL,
  cost_cents INTEGER,
  returned_qty INTEGER NOT NULL DEFAULT 0 CHECK (returned_qty <= qty)
);
CREATE INDEX idx_sale_lines_sale ON sale_lines(sale_id);
CREATE INDEX idx_sale_lines_variant ON sale_lines(variant_id);

CREATE TABLE payments (
  id INTEGER PRIMARY KEY,
  sale_id INTEGER NOT NULL REFERENCES sales(id) ON DELETE CASCADE,
  method TEXT NOT NULL CHECK (method IN ('cash','card','other')),
  amount_cents INTEGER NOT NULL CHECK (amount_cents > 0),
  tendered_cents INTEGER NOT NULL,
  change_cents INTEGER NOT NULL DEFAULT 0,
  reference TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_payments_sale ON payments(sale_id);

CREATE TABLE returns (
  id INTEGER PRIMARY KEY,
  sale_id INTEGER NOT NULL REFERENCES sales(id),
  shift_id INTEGER NOT NULL REFERENCES shifts(id),
  user_id INTEGER NOT NULL REFERENCES users(id),
  created_at TEXT NOT NULL,
  refund_cents INTEGER NOT NULL,
  tax_cents INTEGER NOT NULL,
  method TEXT NOT NULL CHECK (method IN ('cash','card','other')),
  reason TEXT NOT NULL DEFAULT '',
  restock INTEGER NOT NULL
);
CREATE INDEX idx_returns_sale ON returns(sale_id);
CREATE INDEX idx_returns_shift ON returns(shift_id);
CREATE TABLE return_lines (
  id INTEGER PRIMARY KEY,
  return_id INTEGER NOT NULL REFERENCES returns(id) ON DELETE CASCADE,
  sale_line_id INTEGER NOT NULL REFERENCES sale_lines(id),
  qty INTEGER NOT NULL CHECK (qty > 0),
  refund_cents INTEGER NOT NULL,
  tax_cents INTEGER NOT NULL
);

-- Carts parked by the cashier; persisted so they survive a crash.
CREATE TABLE held_carts (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id),
  label TEXT NOT NULL DEFAULT '',
  payload TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY,
  user_id INTEGER,
  username TEXT NOT NULL DEFAULT '',
  action TEXT NOT NULL,
  entity TEXT NOT NULL DEFAULT '',
  entity_id INTEGER,
  detail TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL
);
CREATE INDEX idx_audit_created ON audit_log(created_at);

-- Change feed for future multi-device sync. Rows are written in the same
-- transaction as the change they describe and are never read by POS code.
CREATE TABLE sync_outbox (
  id INTEGER PRIMARY KEY,
  entity TEXT NOT NULL,
  entity_id INTEGER NOT NULL,
  op TEXT NOT NULL CHECK (op IN ('upsert','delete')),
  created_at TEXT NOT NULL,
  synced_at TEXT
);
CREATE INDEX idx_outbox_pending ON sync_outbox(id) WHERE synced_at IS NULL;

-- Output of the simulated receipt printer.
CREATE TABLE simulated_prints (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  content TEXT NOT NULL,
  created_at TEXT NOT NULL
);

INSERT INTO roles(name) VALUES ('admin'), ('manager'), ('cashier');
INSERT INTO role_permissions(role, permission)
  SELECT r.name, p.permission FROM roles r, (
    SELECT 'sell' AS permission UNION SELECT 'discount.unlimited' UNION SELECT 'refund'
    UNION SELECT 'sales.view_all' UNION SELECT 'catalog.manage' UNION SELECT 'inventory.view'
    UNION SELECT 'inventory.adjust' UNION SELECT 'purchasing.manage' UNION SELECT 'shift.operate'
    UNION SELECT 'shift.view_all' UNION SELECT 'reports.view' UNION SELECT 'users.manage'
    UNION SELECT 'settings.manage' UNION SELECT 'backup.manage' UNION SELECT 'audit.view'
  ) p WHERE r.name = 'admin';
INSERT INTO role_permissions(role, permission)
  SELECT 'manager', permission FROM role_permissions
  WHERE role = 'admin' AND permission NOT IN ('users.manage', 'settings.manage');
INSERT INTO role_permissions(role, permission) VALUES ('cashier', 'sell'), ('cashier', 'shift.operate');

INSERT INTO settings(key, value) VALUES
  ('setup_done', '0'), ('store_name', 'My Store'), ('store_address', ''),
  ('currency', 'USD'), ('currency_symbol', '$'),
  ('prices_include_tax', '0'), ('allow_negative_stock', '0'),
  ('cashier_max_discount_pct', '10'),
  ('receipt_footer', 'Thank you for shopping with us.'), ('receipt_seq', '0'),
  ('printer_kind', 'simulated'), ('printer_target', ''), ('printer_width', '42'),
  ('open_drawer_on_cash', '1'), ('device_id', ''),
  ('sync_endpoint', '');
