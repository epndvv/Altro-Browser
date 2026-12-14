import assert from "node:assert/strict";
import { createServer } from "vite";

globalThis.window = new EventTarget();
globalThis.localStorage = { getItem: () => null };
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
});

try {
  const { ipc } = await server.ssrLoadModule("/src/ipc/bridge.ts");
  const {
    applySnapshot, tabs, activeTabId, closedTabs, downloads, downloadsOpen,
    history, bookmarks, favicons, activeDownloadCount,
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

  console.log("OK: demo, tab restoration, privacy and out-of-order downloads");
} finally {
  await server.close();
}
