import { expect, test, type Page } from "@playwright/test";
import { fixture, importDxf, waitForApp } from "./helpers.js";

const url = "http://localhost:4180/";

type Lvp = {
  evaluating: boolean;
  evaluation: { revision: number; layers: { id: string; boundsMm: number[] | null }[] } | null;
  bindings: { bindings: { id: string; file: string | null; layer: string | null }[] };
  sources: { name: string; layers: { name: string; boundsMm: number[] | null }[] }[];
};

const layerBounds = (page: Page, id: string) =>
  page.evaluate((id) => (globalThis as unknown as { lvp: Lvp }).lvp.evaluation!.layers.find((l) => l.id === id)!.boundsMm!, id);

/** Bounds of the imported layer a slot is bound to. */
const slotBounds = (page: Page, slot: string) =>
  page.evaluate((slot) => {
    const lvp = (globalThis as unknown as { lvp: Lvp }).lvp;
    const b = lvp.bindings.bindings.find((x) => x.id === slot)!;
    return lvp.sources.find((s) => s.name === b.file)!.layers.find((l) => l.name === b.layer)!.boundsMm!;
  }, slot);

const settled = (page: Page, after: number) =>
  page.waitForFunction(
    (after) => {
      const lvp = (globalThis as unknown as { lvp: Lvp }).lvp;
      return !lvp.evaluating && (lvp.evaluation?.revision ?? 0) > after;
    },
    after,
    { timeout: 60_000 },
  );
const revision = (page: Page) => page.evaluate(() => (globalThis as unknown as { lvp: Lvp }).lvp.evaluation?.revision ?? 0);

test("a transform layer mirrors copper about the board outline's centre", async ({ page }) => {
  await page.goto(url);
  await waitForApp(page);
  await importDxf(page, fixture("board-islands.dxf"));
  const before = await layerBounds(page, "wl-copper");
  const outline = await slotBounds(page, "src-outline");
  const c = (outline[0]! + outline[2]!) / 2;

  await page.locator(".layer > .row").filter({ has: page.locator(".title", { hasText: /^Copper$/ }) }).locator(".title").click();
  const props = page.locator(".panel").filter({ has: page.locator("h2", { hasText: "Properties" }) });
  await props.getByLabel("transform", { exact: true }).check();
  let r = await revision(page);
  await props.getByLabel("Pivot").selectOption("source:src-outline");
  await settled(page, r);
  r = await revision(page);
  await props.getByLabel("flip X").check();
  await settled(page, r);

  const after = await layerBounds(page, "wl-copper");
  const want = [2 * c - before[2]!, before[1]!, 2 * c - before[0]!, before[3]!];
  after.forEach((v, i) => expect(v).toBeCloseTo(want[i]!, 6));
  await expect(page.locator(".layer > .row").filter({ has: page.locator(".title", { hasText: /^Copper$/ }) })).toContainText("flip X");
});
