import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

// The journeys share one store and run in order.
test.describe.configure({ mode: process.env.E2E_ALL ? "default" : "serial" });

let page: Page;
const errors: string[] = [];

test.beforeAll(async ({ browser }) => {
  page = await (await browser.newContext()).newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
});
test.afterAll(async () => page.close());
test.afterEach(() => expect(errors.splice(0)).toEqual([]));

const nav = (name: string) => page.getByRole("navigation").getByRole("link", { name }).click();
const button = (name: string | RegExp) => page.getByRole("button", { name });
const cartLines = () => page.locator(".lines li:not(.empty-cart)");

async function accessible() {
  // Contrast of the accent colour is a design decision.
  const { violations } = await new AxeBuilder({ page }).disableRules(["color-contrast"]).analyze();
  expect.soft(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}

async function signIn(user: string) {
  await button(new RegExp(`· ${user}`)).click();
  await expect(page.getByRole("navigation")).toBeVisible();
}

test("setup wizard creates the demo store and signs the owner in", async () => {
  await page.goto("/");
  await page.getByLabel("Store name").fill("Journey Cafe");
  await accessible();
  await button("Continue").click();
  await page.getByLabel("Your name").fill("Owner");
  await page.getByLabel("Username").fill("owner");
  await page.getByLabel("Password").fill("correct-horse");
  await button("Continue").click();
  await button("Finish setup").click();
  await expect(page.getByRole("heading", { level: 1, name: "Today" })).toBeVisible();
  await expect(page.getByText("Best sellers today")).toBeVisible();
  await accessible();
});

test("a cash sale is priced, stored and printed", async () => {
  await nav("Sell");
  if (await button("Open shift").isVisible()) {
    await button("Open shift").click();
    await page.getByRole("dialog").getByRole("button", { name: "Open shift" }).click();
  }
  await page.locator(".tile:not(.out)").first().click();
  await expect(cartLines()).toHaveCount(1);
  await accessible();
  await button(/Charge/).click();
  await button("Exact").click();
  await button("Complete sale").click();
  await expect(page.getByLabel("Receipt")).toContainText("TOTAL");
  await button("New sale (Enter)").click();
  await expect(cartLines()).toHaveCount(0);
});

test("a parked cart can be resumed and survives a reload", async () => {
  await page.locator(".tile:not(.out)").first().click();
  await expect(cartLines()).toHaveCount(1);
  await page.getByRole("button", { name: "Park", exact: true }).click();
  await expect(cartLines()).toHaveCount(0);
  await button("Parked").click();
  await button("Resume").click();
  await expect(cartLines()).toHaveCount(1);
  await page.reload();
  await expect(cartLines()).toHaveCount(1);
  await button("Clear").click();
});

test("an item can be returned from the order history", async () => {
  await nav("Orders");
  await accessible();
  await page.locator("tr.click").first().click();
  await button("Return items").click();
  await page.getByLabel(/Return quantity for/).first().fill("1");
  await button(/Refund ≈/).click();
  await expect(page.getByRole("dialog").locator("pre.receipt")).toContainText("Refund (");
  await page.keyboard.press("Escape");
});

test("every management screen renders without accessibility violations", async () => {
  for (const name of ["Today", "Shift", "Stock", "Catalog", "Reports", "Staff", "Settings"]) {
    await nav(name);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await page.waitForLoadState("networkidle");
    await accessible();
  }
});

test("a manual backup appears in the list", async () => {
  await page.getByRole("tab", { name: "Backup & data" }).click();
  await button("Back up now").click();
  await expect(page.getByRole("cell", { name: /^manual-/ })).toBeVisible();
  await button("Check integrity").click();
  await expect(page.getByText("Database and stock ledger are consistent.")).toBeVisible();
});

test("closing the shift reconciles the drawer", async () => {
  await nav("Shift");
  await button("Close shift").click();
  const dialog = page.getByRole("dialog");
  const expected = await dialog.locator("tr.strong td.num").innerText();
  await dialog.getByLabel("Counted cash in the drawer").fill(expected.replace(/[^\d.]/g, ""));
  await dialog.getByRole("button", { name: "Close shift" }).click();
  await expect(page.getByRole("heading", { name: "No open shift" })).toBeVisible();
});

test("a cashier sees only the register screens and not the previous user's cart", async () => {
  await button("Open shift").click();
  await page.getByRole("dialog").getByRole("button", { name: "Open shift" }).click();
  await nav("Sell");
  await page.locator(".tile:not(.out)").first().click();
  await expect(cartLines()).toHaveCount(1);
  await button("Sign out").click();
  await signIn("sam");
  await expect(page.getByRole("navigation").getByRole("link", { name: "Staff" })).toHaveCount(0);
  await expect(page.getByRole("navigation").getByRole("link", { name: "Reports" })).toHaveCount(0);
  await nav("Sell");
  await expect(cartLines()).toHaveCount(0);
});

test("the preview service refuses requests another site could send unasked", async () => {
  const reply = await page.request.post("/rpc", { headers: { "Content-Type": "text/plain" }, data: '{"cmd":"app.status"}' });
  expect(reply.status()).toBe(415);
});

test("an expired session returns to the sign-in screen", async () => {
  await page.evaluate(() => sessionStorage.setItem("tillpoint.token", "stale"));
  await page.reload();
  await expect(button("Sign in")).toBeVisible();
  await signIn("sam");
  await page.waitForLoadState("networkidle");
  // The service forgets the session while the screen stays open.
  await page.route("/rpc", (route) => route.fulfill({ json: { error: { code: "unauthenticated", message: "not signed in" } } }));
  await nav("Orders");
  await expect(button("Sign in")).toBeVisible();
  await page.unroute("/rpc");
});
