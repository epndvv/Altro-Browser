import assert from "node:assert/strict";
import { h, render } from "preact";
import { useState } from "preact/hooks";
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

  const { inlineSuffix } = await server.ssrLoadModule("/src/utils/suggest.ts");
  const wwwSite = { url: "https://www.youtube.com/" };
  assert.equal(inlineSuffix("You", wwwSite), "tube.com");
  assert.equal(inlineSuffix("www.you", wwwSite), "tube.com");
  assert.equal(inlineSuffix("https://www.you", wwwSite), "tube.com/");
  assert.equal(inlineSuffix("youtube.com", wwwSite), "");
  assert.equal(inlineSuffix("video", wwwSite), undefined);

  // Смена вкладки без фокуса не запускает подсказки, поздний ответ не открывает их заново.
  const { useSearchSuggest } = await server.ssrLoadModule("/src/components/SearchSuggest/useSearchSuggest.ts");
  const field = {
    value: "",
    selectionStart: 0,
    selectionEnd: 0,
    setSelectionRange(start, end) { this.selectionStart = start; this.selectionEnd = end; },
  };
  const inputRef = { current: field };
  globalThis.document = { activeElement: field };
  const root = {};
  let search, timer, setDraft, submitted;
  window.setTimeout = (fn) => (timer = fn);
  window.clearTimeout = (fn) => { if (fn === timer) timer = undefined; };
  function Search() {
    const [value, setValue] = useState("https://example.com/");
    setDraft = setValue;
    search = useSearchSuggest({ value, inputRef, onValueChange: setValue, onSubmit: url => { submitted = url; } });
    const displayed = value + search.suffix;
    if (displayed !== field.value) {
      field.value = displayed;
      field.setSelectionRange(displayed.length, displayed.length);
    }
    return null;
  }
  const edit = (value, inputType = "insertText", caret = value.length) => act(() => {
    field.value = value;
    field.setSelectionRange(caret, caret);
    search.change({ inputType });
  });
  const key = async (value) => {
    let swallowed = false;
    await act(() => search.keyDown({ key: value, preventDefault() { swallowed = true; } }));
    return swallowed;
  };
  const selection = () => [field.selectionStart, field.selectionEnd];

  await act(() => render(h(Search), root));
  await act(() => setDraft("ex"));
  assert.equal(timer, undefined);
  await act(search.focus);
  await act(async () => { timer(); search.blur(); });
  assert.equal(search.open, false);

  await act(search.focus);
  await edit("e");
  assert.equal(await key("Delete"), false);
  await act(async () => timer());
  assert.equal(field.value, "e");

  await edit("exa");
  assert.equal(field.value, "example.com");
  await act(async () => timer());
  assert.equal(field.value, "example.com");
  assert.deepEqual(selection(), [3, 11]);

  // Продолжение ввода дополняется сразу, пока обновляется выдача Rust.
  await edit("exam");
  assert.equal(field.value, "example.com");
  assert.deepEqual(selection(), [4, 11]);
  assert.equal(search.suggestions.length, 0);
  assert.equal(search.pendingList[0].url, "https://example.com/");
  assert.equal(await key("Backspace"), true);
  assert.equal(field.value, "exam");
  assert.deepEqual(selection(), [4, 4]);
  await act(async () => timer());
  assert.equal(field.value, "exam");
  assert.equal(search.suggestions[0].url, "https://example.com/");

  await edit("examp");
  assert.deepEqual(selection(), [5, 11]);
  assert.equal(await key("Delete"), true);
  assert.equal(field.value, "examp");
  await act(async () => timer());
  assert.equal(field.value, "examp");

  await edit("exam", "deleteContentBackward");
  await act(async () => timer());
  assert.equal(field.value, "exam");

  await edit("examp");
  field.setSelectionRange(0, 11);
  assert.equal(await key("Backspace"), false);
  await edit("", "deleteContentBackward");
  assert.equal(field.value, "");

  await edit("exap", "insertText", 2);
  await act(async () => timer());
  assert.deepEqual(selection(), [2, 2]);
  await edit("ex");
  field.setSelectionRange(1, 1);
  await act(async () => timer());
  assert.equal(field.value, "ex");
  assert.deepEqual(selection(), [1, 1]);

  await ipc.navTo(id, "https://example.com/watch");
  await ipc.navTo(id, "https://example.com/");
  await edit("example.com");
  await act(async () => timer());
  assert.deepEqual(search.suggestions.map(item => item.url), ["https://example.com/", "https://example.com/watch"]);
  assert.equal(field.value, "example.com");

  // Enter использует реальный URL даже до обновления списка.
  await edit("ex");
  await act(async () => timer());
  await edit("exa");
  assert.equal(field.value, "example.com");
  assert.equal(await key("Enter"), true);
  assert.equal(submitted, "https://example.com/");

  await act(() => setDraft("other"));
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
  console.log("OK: demo, address suggestions, tab restoration, privacy, download ordering, record rows and IPC revisions");
} finally {
  await server.close();
}
