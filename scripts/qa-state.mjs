import assert from "node:assert/strict";
import { h, render } from "preact";
import { act } from "preact/test-utils";
import { createServer } from "vite";

globalThis.window = new EventTarget();
globalThis.localStorage = { getItem: () => null };
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
});

try {
  const { shouldShowChanges } = await server.ssrLoadModule("/src/updater.ts");
  assert.equal(shouldShowChanges("1.0.4", null, null), false);
  assert.equal(shouldShowChanges("1.0.4", null, "1.0.4"), true);
  assert.equal(shouldShowChanges("1.0.4", "1.0.4", null), false);
  assert.equal(shouldShowChanges("1.0.4", "1.0.3", "1.0.5"), false);
  assert.equal(shouldShowChanges("1.0.10", "1.0.9", null), true);
  assert.equal(shouldShowChanges("1.0.9", "1.0.10", null), false);
  assert.equal(shouldShowChanges("2.0.0", "1.9.9", null), true);
  const { rangeFor } = await server.ssrLoadModule("/src/utils/virtualList.ts");
  const offsets = new Float64Array(1001);
  for (let i = 0; i < 1000; i++) offsets[i + 1] = offsets[i] + (i % 20 ? 56 : 44);
  assert.deepEqual(rangeFor(offsets, 0, 600), { start: 0, end: 24 });
  assert.deepEqual(rangeFor(offsets, offsets[500], 600), { start: 491, end: 519 });
  assert.deepEqual(rangeFor(offsets, offsets[500] + 0.1, 600), { start: 492, end: 519 });
  assert.deepEqual(rangeFor(offsets, offsets[999], 600), { start: 990, end: 1000 });

  const { ipc } = await server.ssrLoadModule("/src/ipc/bridge.ts");
  const {
    applySnapshot, tabs, activeTabId, closedTabs, downloads, downloadsOpen,
    history, bookmarks, favicons, activeDownloadCount, extensionNames, activeUrl,
  } = await server.ssrLoadModule("/src/store/app.ts");

  const first = await ipc.tabNew();
  const id = first.activeTabId;
  await ipc.navTo(id, "example.com");
  assert.equal(first.tabs[0].url, "altro://newtab");
  const pinned = await ipc.tabPin(id, true);
  const privateTab = await ipc.tabNew(true);
  const both = await ipc.navTo(privateTab.activeTabId, "private.example");
  assert.equal(both.history.length, 1);
  assert.equal((await ipc.suggest("private")).length, 0);
  assert.equal((await ipc.tabClose(id)).tabs.length, 2);

  // Смена вкладки без фокуса не запускает подсказки, поздний ответ не открывает их заново.
  const { useSearchSuggest } = await server.ssrLoadModule("/src/components/SearchSuggest/useSearchSuggest.ts");
  globalThis.document = {};
  const root = {};
  let search, timer;
  window.setTimeout = (fn) => (timer = fn);
  window.clearTimeout = (fn) => { if (fn === timer) timer = undefined; };
  function Search({ value }) {
    search = useSearchSuggest({ value, inputRef: { current: null } });
    return null;
  }
  await act(() => render(h(Search, { value: "https://example.com/" }), root));
  await act(() => render(h(Search, { value: "ex" }), root));
  assert.equal(timer, undefined);
  await act(search.focus);
  await act(async () => { timer(); search.blur(); });
  assert.equal(search.open, false);
  await act(search.focus);
  await act(async () => timer());
  assert.equal(search.suffix, "ample.com");
  await act(() => render(h(Search, { value: "other" }), root));
  await act(() => render(null, root));
  assert.equal(timer, undefined);

  const full = { ...both, sequence: 10 };
  applySnapshot(full);
  const refs = [tabs, history, bookmarks, favicons].map((s) => s.value);
  const file = { id: "d-1", state: "active", receivedBytes: 40 };
  applySnapshot({ sequence: 12, downloads: [file] });
  assert.equal(activeDownloadCount.value, 1);
  assert.equal(downloadsOpen.value, true);
  downloadsOpen.value = false;
  applySnapshot({ sequence: 13, downloads: [{ ...file, receivedBytes: 80 }] });
  assert.equal(downloadsOpen.value, false);
  [tabs, history, bookmarks, favicons].forEach((s, i) => assert.equal(s.value, refs[i]));

  // Запоздалый ответ закрывает приватную вкладку, сохраняя актуальный прогресс.
  applySnapshot({ ...pinned, sequence: 11 });
  assert.equal(activeTabId.value, id);
  assert.equal(tabs.value.length, 1);
  assert.equal(closedTabs.value.length, 0);
  assert.equal(downloads.value[0].receivedBytes, 80);
  applySnapshot(full);
  assert.equal(tabs.value.length, 1);
  applySnapshot({ ...pinned, tabs: [], activeTabId: null, sequence: 14 });
  applySnapshot({ sequence: 13, downloads: [file] });
  assert.equal(downloads.value.length, 0);
  assert.equal(closedTabs.value.length, 1);
  assert.deepEqual(closedTabs.value[0], { url: "https://example.com/", pinned: true });

  const profile = { ...pinned, sequence: 15, extensionNames: ["Reader"], bookmarks: [
    { id: "b-1", title: "Work", url: "https://example.com/", folder: ["Links"] },
  ] };
  applySnapshot(profile);
  const names = extensionNames.value;
  const links = bookmarks.value;
  const changed = structuredClone(profile);
  changed.tabs[0].title = "Title changed";
  applySnapshot({ ...changed, sequence: 16 });
  assert.equal(extensionNames.value, names);
  assert.equal(bookmarks.value, links);
  assert.equal(activeUrl.value, profile.tabs[0].url);
  assert.equal(tabs.value[0].title, "Title changed");
  applySnapshot({ ...changed, sequence: 17, extensionNames: [], bookmarks: [
    { ...changed.bookmarks[0], folder: ["Moved"] },
  ] });
  assert.deepEqual(extensionNames.value, []);
  assert.deepEqual(bookmarks.value[0].folder, ["Moved"]);

  const [privateCopy, restored] = await Promise.all([
    ipc.tabNew(true, undefined, { input: "https://private.example/copy" }),
    ipc.tabNew(false, undefined, { input: "https://restored.example/", pinned: true }),
  ]);
  assert.ok(privateCopy.tabs.some(t => t.private && t.url === "https://private.example/copy"));
  assert.ok(restored.tabs.some(t => t.pinned && t.url === "https://restored.example/"));
  assert.ok(restored.history.every(h => !h.url.includes("private.example")));
  console.log("OK: demo, tab restoration, privacy and out-of-order downloads");
} finally {
  await server.close();
}
