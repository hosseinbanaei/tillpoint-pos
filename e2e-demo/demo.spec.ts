import { expect, test } from "@playwright/test";

test("every public account signs in, a sale works and a reload starts over", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  const nav = (name: string) => page.getByRole("navigation").getByRole("link", { name }).click();
  const button = (name: string | RegExp) => page.getByRole("button", { name });

  await page.goto("/");
  await expect(page.getByText("backend is simulated")).toBeVisible();
  for (const user of ["sam", "mara", "admin"]) {
    await button(new RegExp(`· ${user}`)).click();
    await expect(page.getByRole("navigation")).toBeVisible();
    if (user !== "admin") await button("Sign out").click();
  }

  for (const screen of ["Today", "Orders", "Shift", "Stock", "Catalog", "Reports", "Staff", "Settings"]) {
    await nav(screen);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  }

  await nav("Sell");
  await button("Open shift").click();
  await page.getByRole("dialog").getByRole("button", { name: "Open shift" }).click();
  await page.locator(".tile:not(.out)").first().click();
  await button(/Charge/).click();
  await button("Exact").click();
  await button("Complete sale").click();
  await expect(page.getByLabel("Receipt")).toContainText("TOTAL");

  await button(/New sale/).click();
  await button("Reset demo").click();
  await expect(button(/· sam/)).toBeVisible();
  expect(errors).toEqual([]);
});
