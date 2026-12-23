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

  const { buildRows } = await server.ssrLoadModule("/src/utils/recordRows.ts");
  const { dayLabel } = await server.ssrLoadModule("/src/utils/dates.ts");
  const midnight = new Date(2026, 2, 9).getTime() / 1000;
  const visit = { id: "1", visitedAt: midnight - 1, title: "Тест", url: "https://пример.рф/" };
  const visits = [visit, { ...visit, id: "2", visitedAt: midnight }, { ...visit, id: "3" }];
  const grouped = buildRows(visits, "тест");
  assert.equal(grouped.count, 3);
  assert.deepEqual(grouped.rows.map(r => r.label ?? r.item.id), [
    dayLabel(midnight - 1), "3", dayLabel(midnight), "2", dayLabel(midnight - 1), "1",
  ]);
  assert.equal(new Set(grouped.rows.map(r => r.key)).size, grouped.rows.length);
  assert.equal(buildRows(visits, "xn--e1afmkfd").count, 3);
  assert.equal(buildRows([{ ...visit, title: "changed" }], "тест").count, 0);
  const download = { id: "d", fileName: "Example.zip", url: visit.url, startedAt: midnight - 1 };
  assert.equal(buildRows([download], "zip").rows[0].label, dayLabel(midnight - 1));
  assert.equal(buildRows([{ ...download, finishedAt: midnight }], "").rows[0].label, dayLabel(midnight));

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

  applySnapshot({ ...profile, recordsRevision: 20, sequence: 18 });
  const saved = bookmarks.value;
  applySnapshot({ ...profile, recordsRevision: 20, sequence: 19, bookmarks: [], history: [] });
  assert.equal(bookmarks.value, saved);
  assert.equal(history.value.length, profile.history.length);
  applySnapshot({ ...profile, recordsRevision: 22, sequence: 20, bookmarks: [], history: [] });
  assert.equal(bookmarks.value.length + history.value.length, 0);
  applySnapshot({ ...profile, recordsRevision: 20, sequence: 19 });
  assert.equal(bookmarks.value.length + history.value.length, 0);

  const [privateCopy, restored] = await Promise.all([
    ipc.tabNew(true, undefined, { input: "https://private.example/copy" }),
    ipc.tabNew(false, undefined, { input: "https://restored.example/", pinned: true }),
  ]);
  assert.ok(privateCopy.tabs.some(t => t.private && t.url === "https://private.example/copy"));
  assert.ok(restored.tabs.some(t => t.pinned && t.url === "https://restored.example/"));
  assert.ok(restored.history.every(h => !h.url.includes("private.example")));
  // A command must restore only the portions acknowledged by the backend,
  // even when an empty array means the last item really was removed.
  const known = { ...profile, faviconRevision: 7, recordsRevision: 12, favicons: { example: "icon" } };
  let reply = { ...known, history: [], bookmarks: [], favicons: {} };
  window.__TAURI_INTERNALS__ = {
    async invoke(command, args) {
      assert.equal(args.faviconRevision, 7);
      assert.equal(args.recordsRevision, 12);
      assert.equal(args.id, id);
      assert.ok(["nav_to", "tab_move", "download_pause", "history_remove", "bookmark_remove"].includes(command));
      return structuredClone(reply);
    },
  };
  const { ipc: desktop } = await server.ssrLoadModule("/src/ipc/bridge.ts?desktop-test");
  for (const result of [
    await desktop.navTo(id, "altro://settings", known),
    await desktop.tabMove(id, 1, known),
    await desktop.downloadPause(id, known),
  ]) {
    assert.equal(result.favicons, known.favicons);
    assert.equal(result.bookmarks, known.bookmarks);
    assert.equal(result.history, known.history);
  }
  reply.recordsRevision++;
  const removed = await desktop.historyRemove(id, known);
  assert.deepEqual(removed.history, []);
  assert.equal(removed.favicons, known.favicons);
  reply.faviconRevision++;
  const changedBoth = await desktop.bookmarkRemove(id, known);
  assert.deepEqual(changedBoth.bookmarks, []);
  assert.deepEqual(changedBoth.favicons, {});
  delete window.__TAURI_INTERNALS__;
  console.log("OK: demo, tab restoration, privacy, download ordering, record rows and IPC revisions");
} finally {
  await server.close();
}
