import { expect, test, type Page } from "@playwright/test";

const epoch = "11111111-1111-4111-8111-111111111111";
const live = "11111111-1111-4111-8111-111111111112";
const trash = "11111111-1111-4111-8111-111111111113";
const content = [
  "# Preview title",
  "Token **two** and token.",
  "![Private image](djhx:attachment/sha256/" + "a".repeat(64) + "?h=30&w=40)",
  "- [ ] Work item",
  "```\nline1\nline2\n```",
  "Final paragraph",
].join("\n\n");

function note(deleted: boolean) {
  return {
    id: deleted ? trash : live,
    title: deleted ? "Removed" : "Active",
    content,
    rev: "1",
    seq: "1",
    deleted,
    purged: false,
    conflict: null,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    snippet: "",
    segments: [],
    title_segments: [],
    hit_count: 1,
  };
}

/** Deterministic old-page races, with no real login, clipboard or external request. */
async function isolate(page: Page) {
  const writes: string[] = [];
  await page.route("**/web-api/**", async (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.slice("/web-api".length);
    if (route.request().method() !== "GET") writes.push(path);
    if (path === "/session")
      return route.fulfill({
        json: {
          epoch,
          session_tag: "fixture",
          username: "Synthetic",
          user_id: live,
          device_id: trash,
          protocol_version: 2,
        },
      });
    if (path === "/v1/sync/status")
      return route.fulfill({
        json: { epoch, head_seq: "1", protocol_version: 2, capabilities: [] },
      });
    if (path === "/v1/events")
      return route.fulfill({
        contentType: "text/event-stream",
        body: ": fixture\n\n",
      });
    if (path === "/notes") {
      const deleted = url.searchParams.get("deleted");
      return route.fulfill({
        json: {
          notes:
            deleted === "all"
              ? [note(true), note(false)]
              : [note(deleted === "true")],
          next_cursor: null,
        },
      });
    }
    if (path === "/notes/" + live || path === "/notes/" + trash)
      return route.fulfill({ json: note(path.endsWith(trash)) });
    return route.fulfill({
      status: 503,
      json: { error: { code: "NETWORK_ERROR" } },
    });
  });
  return writes;
}

test("commits section and location only after a successful response, retrying the requested view", async ({
  page,
}) => {
  const writes = await isolate(page);
  await page.goto("/app/");
  const rows = page.getByTestId("note-row");
  await expect(rows).toContainText("Active");
  const toggle = page.getByTestId("show-trash");
  let reject!: () => void;
  const blocked = new Promise<void>((resolve) => {
    reject = resolve;
  });
  await page.route(
    "**/web-api/notes?deleted=true*",
    async (route) => {
      await blocked;
      await route.fulfill({
        status: 503,
        json: { error: { code: "NETWORK_ERROR" } },
      });
    },
    { times: 1 },
  );
  await toggle.click();
  await expect(page.locator('.index-heading [role="status"]')).toBeVisible();
  await expect(rows).toContainText("Active");
  expect(new URL(page.url()).search).toBe("");
  reject();
  const retry = page.locator('.note-index [role="alert"] button');
  await expect(retry).toBeVisible();
  await expect(rows).toContainText("Active");
  await retry.click();
  await expect(rows).toContainText("Removed");
  expect(new URL(page.url()).searchParams.get("view")).toBe("trash");
  await page.reload();
  await expect(rows).toContainText("Removed");
  await toggle.click();
  await expect(rows).toContainText("Active");
  expect(writes).toEqual([]);
});

test("preview select all and plain copy stay inside rendered prose", async ({
  page,
}) => {
  await isolate(page);
  await page.goto("/app/");
  await page.getByTestId("note-row").click();
  await page.getByTestId("preview-mode").click();
  const preview = page.getByTestId("note-preview");
  await preview.locator("h1").click();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+a");
  const range = await preview.evaluate((node) => {
    const selection = window.getSelection()!;
    return {
      inside: node.contains(selection.getRangeAt(0).commonAncestorContainer),
      value: selection.toString(),
    };
  });
  expect(range.inside).toBeTruthy();
  expect(range.value).toContain("Final paragraph");
  // No actual clipboard write, regardless of browser permissions.
  const copy = () =>
    preview.evaluate((node) => {
      const data = new DataTransfer();
      const event = new Event("copy", { bubbles: true, cancelable: true });
      Object.defineProperty(event, "clipboardData", { value: data });
      node.dispatchEvent(event);
      return { text: data.getData("text/plain"), types: [...data.types] };
    });
  const all = await copy();
  expect(all.types).toEqual(["text/plain"]);
  expect(all.text).toContain("Token two and token.");
  expect(all.text).toContain("line1\nline2");
  expect(all.text).toContain("Private image");
  expect(all.text).not.toContain("djhx:");
  await preview.locator("strong").evaluate((word) => {
    const range = document.createRange();
    range.selectNodeContents(word);
    const selection = window.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
  });
  expect((await copy()).text).toBe("two");
});

test("trash uses read-only rendered find and does not change the ordinary editor mode", async ({
  page,
}) => {
  const writes = await isolate(page);
  await page.goto("/app/?view=trash");
  await page.getByTestId("note-row").click();
  await expect(page.getByTestId("restore-note")).toBeVisible();
  await expect(page.getByTestId("editor-source")).toBeHidden();
  await expect(page.getByTestId("preview-mode")).toHaveCount(0);
  await expect(page.getByTestId("attach-image")).toHaveCount(0);
  const preview = page.getByTestId("note-preview");
  await expect(preview.locator("[role=checkbox]")).toHaveAttribute(
    "aria-readonly",
    "true",
  );
  await preview.locator("h1").click();
  await page.keyboard.press("Control+f");
  const find = page.locator(".preview-find input");
  await find.fill("token");
  await expect(page.locator(".preview-find .feedback")).toHaveText("1 / 2");
  await find.press("F3");
  await expect(page.locator(".preview-find .feedback")).toHaveText("2 / 2");
  await find.fill("Token two");
  await expect(page.locator(".preview-find .feedback")).toHaveText("1 / 1");
  await find.fill("**two**");
  await expect(page.locator(".preview-find .feedback")).toContainText(
    "Markdown",
  );
  await find.press("Control+h");
  await expect(page.locator(".preview-find input")).toHaveCount(1);
  await find.press("Escape");
  await expect(find).toBeHidden();
  if (await page.locator(".back-button").isVisible())
    await page.locator(".back-button").click();
  await page.getByTestId("show-trash").click();
  await expect(page.getByTestId("note-row")).toContainText("Active");
  await page.getByTestId("note-row").click();
  await expect(page.getByTestId("editor-source")).toBeVisible();
  expect(writes).toEqual([]);
});

test("a cancelled request and an older load-more cannot replace a subsequent section", async ({
  page,
}) => {
  await isolate(page);
  await page.route(
    "**/web-api/notes?*",
    (route) =>
      route.fulfill({
        json: { notes: [note(false)], next_cursor: "older" },
      }),
    { times: 1 },
  );
  await page.goto("/app/");
  const rows = page.getByTestId("note-row");
  const toggle = page.getByTestId("show-trash");
  await expect(rows).toContainText("Active");
  let complete!: () => void;
  const suspended = new Promise<void>((resolve) => {
    complete = resolve;
  });
  await page.route(
    "**/web-api/notes?*",
    async (route) => {
      const append = new URL(route.request().url()).searchParams.has("cursor");
      await suspended;
      await route.fulfill({
        json: {
          notes: [{ ...note(false), title: append ? "Old page" : "Cancelled" }],
          next_cursor: "stale",
        },
      });
    },
    { times: 2 },
  );
  const appending = page.waitForRequest((req) =>
    req.url().includes("cursor=older"),
  );
  await page.locator(".more-button").click();
  await appending;
  await toggle.click();
  await expect(page.locator('.index-heading [role="status"]')).toBeVisible();
  await toggle.click();
  await expect(page.locator('.index-heading [role="status"]')).toBeHidden();
  await expect(rows).toContainText("Active");
  await toggle.click();
  await expect(rows).toContainText("Removed");
  complete();
  await expect(page.locator(".more-button")).toHaveCount(0);
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText("Removed");
});

test("manual switching discards the previous deep link and keeps merged trash hits read only", async ({
  page,
}) => {
  const writes = await isolate(page);
  await page.goto("/app/notes/" + live);
  await expect(page.getByTestId("editor-source")).toBeVisible();
  const list = async () => {
    const back = page.getByTestId("back-to-list");
    if (await back.isVisible()) await back.click();
  };
  await list();
  const toggle = page.getByTestId("show-trash");
  await toggle.click();
  await expect(page.getByTestId("note-row")).toContainText("Removed");
  expect(new URL(page.url()).pathname).toBe("/app/");
  await page.reload();
  await expect(page.getByTestId("note-row")).toContainText("Removed");
  await expect(page.getByTestId("editor-source")).toHaveCount(0);
  await toggle.click();
  await expect(page.getByTestId("note-row")).toContainText("Active");
  await page.getByTestId("search-notes").fill("**two**");
  await page.locator(".search-scope select").selectOption("all");
  await expect(page.getByTestId("note-row")).toHaveCount(2);
  await page.getByTestId("note-row").filter({ hasText: "Removed" }).click();
  await expect(page.getByTestId("restore-note")).toBeVisible();
  await expect(page.locator(".preview-find .feedback")).toContainText(
    "Markdown",
  );
  await expect(page.getByTestId("editor-source")).toBeHidden();
  expect(writes).toEqual([]);
});

test("split selection follows focus and respects composition and focused inputs", async ({
  page,
}) => {
  await isolate(page);
  await page.goto("/app/");
  await page.getByTestId("note-row").click();
  await page.locator(".mode-switch button").nth(2).click();
  const preview = page.getByTestId("note-preview");
  const source = page.getByTestId("editor-source");
  await expect(source).toBeVisible();
  await preview.focus();
  const prevented = await preview.evaluate((node) => {
    const press = (isComposing: boolean) => {
      const event = new KeyboardEvent("keydown", {
        bubbles: true,
        cancelable: true,
        metaKey: true,
        key: "a",
        isComposing,
      });
      node.dispatchEvent(event);
      return event.defaultPrevented;
    };
    return [press(true), press(false)];
  });
  expect(prevented).toEqual([false, true]);
  await source.locator(".cm-content").click();
  await page.keyboard.press("Control+a");
  expect(
    await source.evaluate((node) =>
      node.contains(window.getSelection()?.anchorNode ?? null),
    ),
  ).toBeTruthy();
});

test("restores independent long-list anchors over twenty hops", async ({
  page,
}) => {
  test.setTimeout(90000);
  await isolate(page);
  await page.route("**/web-api/notes?*", async (route) => {
    const deleted =
      new URL(route.request().url()).searchParams.get("deleted") === "true";
    const list = Array.from({ length: 45 }, (_, index) => ({
      ...note(deleted),
      id: live.slice(0, -3) + String(index + (deleted ? 100 : 200)),
      title: (deleted ? "Trash" : "Live") + " " + index,
    }));
    await route.fulfill({ json: { notes: list, next_cursor: null } });
  });
  await page.goto("/app/");
  const rows = page.getByTestId("note-row");
  const scroller = page.locator(".note-results");
  const toggle = page.getByTestId("show-trash");
  await expect(rows).toHaveCount(45);
  await scroller.evaluate((el) => {
    el.scrollTop = 1276;
  });
  for (let i = 0; i < 20; i++) {
    await toggle.click();
    await expect(rows.first()).toContainText(i % 2 ? "Live 0" : "Trash 0");
    if (!i)
      await scroller.evaluate((el) => {
        el.scrollTop = 728;
      });
    await expect
      .poll(() => scroller.evaluate((el) => el.scrollTop))
      .toBe(i % 2 ? 1276 : 728);
  }
});
