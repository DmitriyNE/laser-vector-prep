import { expect, test, type Page } from "@playwright/test";
import { waitForApp } from "./helpers.js";

const url = "http://localhost:4180/";

/** A DXF without `$INSUNITS`: one 10 × 5 rectangle on layer A, its corner at (1, 2). */
const unitless = Buffer.from(
  ["0", "SECTION", "2", "ENTITIES", "0", "LWPOLYLINE", "8", "A", "90", "4", "70", "1"]
    .concat(["10", "1", "20", "2", "10", "11", "20", "2", "10", "11", "20", "7", "10", "1", "20", "7"])
    .concat(["0", "ENDSEC", "0", "EOF", ""])
    .join("\n"),
);

const source = (page: Page) =>
  page.evaluate(() => {
    const s = (globalThis as unknown as { lvp: { sources: { boundsMm: number[]; settings: Record<string, unknown> }[] } }).lvp.sources[0]!;
    return JSON.parse(JSON.stringify(s)) as { boundsMm: number[]; settings: Record<string, unknown> };
  });

function expectBounds(got: number[], want: number[]) {
  expect(got).toHaveLength(4);
  got.forEach((v, i) => expect(v).toBeCloseTo(want[i]!, 9));
}

test("import settings: units, placement and curve tolerance read a file again", async ({ page }) => {
  await page.goto(url);
  await waitForApp(page);
  await page.locator('input[type="file"][accept*="dxf"]').setInputFiles({ name: "plate.dxf", mimeType: "application/dxf", buffer: unitless });
  const units = page.locator(".source select.units");
  const size = page.locator(".source .size");
  await expect(units).toHaveValue("");
  await expect(units.locator("option:checked")).toHaveText("mm?");
  await expect(units).toHaveClass(/assumed/);
  await expect(size).toHaveText("10.000 × 5.000 mm");

  // The drawing was in inches.
  await units.selectOption("in");
  await expect(size).toHaveText("254.000 × 127.000 mm");
  await expect(units).toHaveClass(/set/);
  expectBounds((await source(page)).boundsMm, [25.4, 50.8, 279.4, 177.8]);

  // Mirrored in x, then a quarter turn, about the file's origin: (x, y) -> (-y, -x).
  await page.locator(".source .adjust").click();
  await page.locator(".placement").getByLabel("flip X").check();
  await expect(page.locator(".source .placed")).toHaveText("flip X");
  await page.locator(".placement select").selectOption("1");
  await expect(page.locator(".source .placed")).toHaveText("flip X 90°");
  expectBounds((await source(page)).boundsMm, [-177.8, -279.4, -50.8, -25.4]);
  const scale = page.locator(".placement input.scale");
  await scale.fill("0.5");
  await scale.press("Enter");
  await expect(size).toHaveText("63.500 × 127.000 mm");

  // Back to the file's own (assumed) units; the placement stays.
  await units.selectOption("");
  await expect(size).toHaveText("2.500 × 5.000 mm");
  await expect(units).toHaveClass(/assumed/);

  // One curve tolerance for every file, among the collapsed import settings.
  await page.getByText("Import settings").click();
  const tolerance = page.locator("label.tolerance").getByLabel("Curve tolerance (mm)");
  await expect(tolerance).toHaveValue("0.001");
  await tolerance.fill("0.01");
  await tolerance.press("Enter");
  await expect.poll(async () => (await source(page)).settings.toleranceMm).toBe(0.01);
  expect((await source(page)).settings).toEqual({ scale: 0.5, flipX: true, flipY: false, quarterTurns: 1, toleranceMm: 0.01 });
});
