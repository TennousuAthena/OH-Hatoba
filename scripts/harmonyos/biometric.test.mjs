import assert from "node:assert/strict";
import fs from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import vm from "node:vm";

// Run the real ArkTS service in isolation with a simulated UserAuth widget. HUKS
// token verification, sensor behavior and system UI still require device tests.
const ts = createRequire(new URL("../../apps/desktop/package.json", import.meta.url))("typescript");
const source = new URL("../../platform/harmonyos/entry/src/main/ets/host/SystemServices.ets", import.meta.url);
const { outputText } = ts.transpileModule(fs.readFileSync(source, "utf8"), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
});
const FINGERPRINT = 4, FACE = 2, PIN = 1, ATL2 = 20000, SUCCESS = 12500000;
const challenge = Array.from({ length: 32 }, (_, i) => i);
const failed = { id: 7, ok: false };

function fixture(diagnostics = false) {
  const state = { available: [FINGERPRINT, FACE], huks: true, extension: true, current: true, requests: [], probes: [] };
  const userAuth = {
    UserAuthType: { FINGERPRINT, FACE, PIN },
    AuthTrustLevel: { ATL2 },
    UserAuthResultCode: { SUCCESS },
    getAvailableStatus(type, level) {
      state.probes.push([type, level]);
      if (!state.available.includes(type)) throw Error("unavailable");
    },
    getUserAuthInstance(params, widget) {
      const request = {
        params, widget, cancelled: false, removed: false,
        on(event, callback) {
          if (state.failure === "on") throw Error("registration failed");
          if (event === "result") this.callback = callback;
        },
        off(event) {
          this.removed = event === "result";
          if (state.failure === "off") throw Error("unsubscribe failed");
        },
        start() {
          if (state.failure === "start") throw Error("busy");
        },
        cancel() {
          this.cancelled = true;
          if (state.failure === "cancel") throw Error("widget already closed");
        },
        // Retain the callback so the test can deliver an already queued late result.
        reply(authType, result = SUCCESS, length = 4) {
          const token = new Uint8Array(length).fill(77);
          this.callback.onResult({ authType, result, token });
          assert.ok(token.every(byte => byte === 0), "clear the SDK token after handling it");
        },
      };
      state.requests.push(request);
      return request;
    },
  };
  const exports = {};
  vm.runInNewContext(outputText, {
    exports,
    require: name => name === "@kit.UserAuthenticationKit" ? { userAuth } : {},
    canIUse: name => name === "SystemCapability.UserIAM.UserAuth.Core" ||
      (name === "SystemCapability.Security.Huks.Core" && state.huks) ||
      (name === "SystemCapability.Security.Huks.Extension" && state.extension),
    setTimeout(fn) { state.timeout = fn; return 1; },
    clearTimeout() { state.timeout = undefined; },
  });
  const service = new exports.SystemServices({}, () => state.current, diagnostics);
  async function call(method, args = {}) {
    return JSON.parse(await service.process(JSON.stringify({ id: 7, method, args })));
  }
  return {
    state, service,
    mask: async () => (await call("biometric_types")).result,
    auth: (mask, bytes = challenge) => call("biometric_auth", { mask, challenge: bytes }),
  };
}

test("diagnostics and systems without HUKS cannot launch authentication", async () => {
  for (const [diagnostics, hasHuks, extension] of [[true, true, true], [false, false, true], [false, true, false]]) {
    const { state, mask, auth } = fixture(diagnostics);
    state.huks = hasHuks;
    state.extension = extension;
    assert.equal(await mask(), 0);
    assert.deepEqual(await auth(3), failed);
    assert.equal(state.probes.length, 0);
    assert.equal(state.requests.length, 0);
  }
});

test("the requested HUKS policy intersects current ATL2 capabilities without a PIN fallback", async () => {
  const { state, mask, auth } = fixture();
  assert.equal(await mask(), 3);
  assert.deepEqual(state.probes, [[FINGERPRINT, ATL2], [FACE, ATL2]]);
  for (const [available, wireMask, requested, expected] of [
    [[FINGERPRINT, FACE], 3, 3, [FINGERPRINT, FACE]],
    [[FINGERPRINT, FACE], 3, 1, [FINGERPRINT]],
    [[FINGERPRINT, FACE], 3, 2, [FACE]],
    [[FACE], 2, 3, [FACE]],
    [[FINGERPRINT], 1, 3, [FINGERPRINT]],
  ]) {
    state.available = available;
    assert.equal(await mask(), wireMask);
    const pending = auth(requested);
    const prompt = state.requests.at(-1);
    assert.deepEqual([...prompt.params.authType], expected);
    assert.deepEqual([...prompt.params.challenge], challenge);
    assert.equal(prompt.params.authTrustLevel, ATL2);
    if (expected.length === 2) assert.ok(prompt.widget.navigationButtonText);
    prompt.reply(expected[0]);
    assert.deepEqual(await pending, { id: 7, ok: true, result: [77, 77, 77, 77] });
    assert.ok(prompt.removed);
    assert.equal(state.timeout, undefined);
  }
  assert.deepEqual(await auth(2), failed);
  state.available = [];
  assert.equal(await mask(), 0);
  assert.deepEqual(await auth(3), failed);
});

test("invalid policies and malformed challenges fail before opening the system prompt", async () => {
  const { auth, state } = fixture();
  for (const mask of [undefined, null, 0, -1, 4, "3", 1.5]) assert.deepEqual(await auth(mask), failed);
  for (const bytes of [null, {}, "x".repeat(32), challenge.slice(1), [...challenge, 2],
    ...[-1, 1.5, 256, "0"].map(byte => [byte, ...challenge.slice(1)])]) {
    assert.deepEqual(await auth(1, bytes), failed);
  }
  assert.equal(state.requests.length, 0);
});

test("cancel, lockout, wrong authentication type and invalid token sizes never return a token", async () => {
  const { auth, state } = fixture();
  for (const args of [[PIN], [FACE], [undefined], [FINGERPRINT, 12500003], [FINGERPRINT, 12500009],
    [FINGERPRINT, SUCCESS, 0], [FINGERPRINT, SUCCESS, 1025]]) {
    const pending = auth(1);
    state.requests.at(-1).reply(...args);
    assert.deepEqual(await pending, failed);
  }
  const pending = auth(1);
  state.current = false;
  state.requests.at(-1).reply(FINGERPRINT);
  assert.deepEqual(await pending, failed);
});

test("timeout and page cancellation unsubscribe, and late results cannot replace a new request", async () => {
  const { state, service, auth } = fixture();
  for (const failure of ["on", "start"]) {
    state.failure = failure;
    assert.deepEqual(await auth(3), failed);
    assert.equal(state.timeout, undefined);
  }
  for (const failure of ["cancel", "off", undefined]) {
    state.failure = failure;
    const pending = auth(3);
    const previous = state.requests.at(-1);
    if (failure) service.cancelAuthentication();
    else state.timeout();
    assert.deepEqual(await pending, failed);
    assert.ok(previous.cancelled && previous.removed);
    assert.equal(state.timeout, undefined);
    const next = auth(1);
    previous.reply(FACE);
    assert.deepEqual(await auth(1), failed);
    state.requests.at(-1).reply(FINGERPRINT);
    assert.deepEqual(await next, { id: 7, ok: true, result: [77, 77, 77, 77] });
  }
});
