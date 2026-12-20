import assert from "node:assert/strict";
import fs from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import vm from "node:vm";

// Simulate FilePicker at the ArkTS boundary. The OS dialog, URI lifetime and
// collision naming on actual storage providers still need device coverage.
const ts = createRequire(new URL("../../apps/desktop/package.json", import.meta.url))("typescript");
const source = new URL("../../platform/harmonyos/entry/src/main/ets/host/SystemServices.ets", import.meta.url);
const { outputText } = ts.transpileModule(fs.readFileSync(source, "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
});
const uri = name => "file://docs/Download/" + encodeURIComponent(name);
const success = result => ({ id: 4, ok: true, result });
const failed = { id: 4, ok: false };

function fixture() {
  const state = { current: true, picks: [], opened: [], grants: [], closed: [], save: names => names.map(uri) };
  const picker = {
    DocumentSaveOptions: class {},
    DocumentViewPicker: class {
      save(options) {
        state.picks.push(JSON.parse(JSON.stringify(options)));
        return state.save(options.newFileNames);
      }
    },
  };
  const fileUri = {
    FileUri: class {
      constructor(value) { this.name = decodeURIComponent(value.split("/").at(-1)); }
    },
  };
  const fileIo = {
    OpenMode: { WRITE_ONLY: 1, READ_ONLY: 0 },
    openSync(path, mode) { state.opened.push([path, mode]); return { fd: 42 }; },
    closeSync(fd) { state.closed.push(fd); },
  };
  const native = {
    grant(fd, name, write) {
      state.grants.push([fd, name, write]);
      return JSON.stringify({ ok: !state.rejectGrant, result: "grant://test/" + name });
    },
  };
  const exports = {};
  vm.runInNewContext(outputText, {
    exports,
    canIUse: () => true,
    require(name) {
      if (name === "@kit.CoreFileKit") return { picker, fileIo, fileUri };
      if (name === "libhatoba.so") return { __esModule: true, default: native };
      return {};
    },
  });
  const service = new exports.SystemServices({}, () => state.current, false);
  async function call(method, args) {
    return JSON.parse(await service.process(JSON.stringify({ id: 4, method, args })));
  }
  return {
    state,
    pick: names => call("pick_save_files", { names }),
    open: uri => call("open_save_target", { uri }),
    single: (defaultName, extensions) => call("pick_save_path", { defaultName, extensions }),
    capabilities: () => call("capabilities", {}),
  };
}

test("reports serial access independently of the system folder picker", async () => {
  const { capabilities } = fixture();
  const reply = await capabilities();
  assert.equal(reply.ok, true);
  assert.equal(reply.result.folderPicker, true);
  assert.equal(reply.result.serialPort, false);
});

test("terminal export allows either plain text suffix and registers the selected name", async () => {
  const { state, single } = fixture();
  state.save = () => [uri("console.log")];
  assert.deepEqual(await single("console.txt", ["txt", "log"]), success("grant://test/console.log"));
  assert.deepEqual(state.picks, [{ newFileNames: ["console.txt"], fileSuffixChoices: ["Files|.txt,.log"] }]);
  assert.deepEqual(state.grants, [[42, "console.log", true]]);
});

test("one default save request restores input order and opens only the requested descriptor", async () => {
  const { state, pick, open } = fixture();
  const names = ["主机 日志.txt", "100%.log", "a%20b", "a b"];
  state.save = input => input.reverse().map(uri);
  assert.deepEqual(await pick(names), success(names.map(uri)));
  assert.deepEqual(state.picks, [{ newFileNames: names }]);
  assert.deepEqual(state.opened, []);
  assert.deepEqual(await open(uri(names[0])), success({ openedSaveTarget: "grant://test/" + names[0] }));
  assert.deepEqual(state.opened, [[uri(names[0]), 1]]);
  assert.deepEqual(state.grants, [[42, names[0], true]]);
  assert.deepEqual(state.closed, [42]);
  state.rejectGrant = true;
  assert.deepEqual(await open(uri(names[1])), failed);
  assert.deepEqual(state.closed, [42, 42]);
});

test("numbered collisions and one unambiguous rename are mapped by name", async () => {
  const { state, pick } = fixture();
  const names = ["a.txt", "b.log", "archive.tar.gz", "README"];
  const saved = ["a (1).txt", "b(2).log", "archive.tar (11).gz", "custom"].map(uri);
  state.save = () => saved.slice().reverse();
  assert.deepEqual(await pick(names), success(saved));
  const numbered = ["a.txt", "a (1).txt"];
  state.save = () => numbered.map(uri).reverse();
  assert.deepEqual(await pick(numbered), success(numbered.map(uri)));
});

test("rejects malformed, partial, duplicate and ambiguous results before opening any file", async () => {
  const { state, pick } = fixture();
  const a = uri("a");
  for (const items of [null, "ab", [a], [a, uri("b"), uri("c")], [a, a], [a, "file://docs/other/a"],
    [a, uri("a (2)")], [uri("c"), uri("d")], [a, null], [a, ""], [a, "/b"], [a, uri("..")],
    [a, uri("x/b")], [a, uri("x".repeat(256))], [a, "file://docs/%2e%2e/b"]]) {
    state.save = () => items;
    assert.deepEqual(await pick(["a", "b"]), failed);
  }
  state.save = () => [uri("a (1).log"), uri("renamed.log")];
  assert.deepEqual(await pick(["a.log", "a .log"]), failed);
  state.save = () => [uri("a (1).txt"), uri("a (2).txt")];
  assert.deepEqual(await pick(["a.txt", "a (1).txt"]), failed);
  assert.deepEqual(state.opened, []);
});

test("validates UTF-8 filename length, count and distinct basenames before launching Picker", async () => {
  const { state, pick } = fixture();
  const limit = Array.from({ length: 500 }, (_, i) => String(i));
  for (const names of [null, undefined, "a", [], ["a", "a"], [...limit, "extra"],
    ...[null, 4, ".", "..", " ", "", "a/b", "a\\b", "\0", "a\n", "a".repeat(256), "文".repeat(86)].map(v => [v])]) {
    assert.deepEqual(await pick(names), failed);
  }
  assert.deepEqual(state.picks, []);
  limit[0] = "文".repeat(85);
  assert.deepEqual(await pick(limit), success(limit.map(uri)));
  assert.equal(state.picks.length, 1);
  assert.deepEqual(state.opened, []);
});

test("cancel, Picker error and page replacement release the busy state without stale grants", async () => {
  const { state, pick, single, open } = fixture();
  state.save = () => [];
  assert.deepEqual(await pick(["a"]), success([]));
  state.save = () => Promise.reject(Error("Picker unavailable"));
  assert.deepEqual(await pick(["a"]), failed);
  let finish;
  state.save = () => new Promise(resolve => { finish = resolve; });
  const pending = pick(["a"]);
  assert.deepEqual(await pick(["b"]), failed);
  assert.deepEqual(await single("c"), failed);
  state.current = false;
  finish([uri("a")]);
  assert.deepEqual(await pending, failed);
  assert.deepEqual(await open(uri("a")), failed);
  state.current = true;
  for (const path of [null, "", "/private", "file://", "file://docs/../x", "file://docs/a%00", "http://host/file"]) {
    assert.deepEqual(await open(path), failed);
  }
  assert.deepEqual(state.opened, []);
  state.save = names => names.map(uri);
  assert.deepEqual(await single("z"), success("grant://test/z"));
  assert.deepEqual(state.opened, [[uri("z"), 1]]);
});
