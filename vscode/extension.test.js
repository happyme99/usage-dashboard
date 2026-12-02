"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

test("sidebar serves live data through webview messaging and keeps terminal focus", async () => {
  const commands = [];
  const notifications = [];
  const source = fs.readFileSync(path.join(__dirname, "extension.js"), "utf8");
  const module = {exports:{}};
  const mockVscode = {
    workspace: {
      getConfiguration: () => ({get: () => path.resolve(__dirname, "../target/release/usage")}),
    },
    commands: {executeCommand: async name => { commands.push(name); }},
    window: {showErrorMessage: message => notifications.push(message)},
  };
  vm.runInNewContext("(function(require,module){" + source + "\n})", {URLSearchParams,URL,setTimeout,clearTimeout,Buffer})(name => name === "vscode" ? mockVscode : require(name), module);
  const {Monitor, parseOptions} = module.exports;
  assert.equal(parseOptions({}).remaining, true);
  assert.equal(parseOptions({remaining:false}).remaining, false);
  assert.equal(parseOptions({interval:"bad",window:"bad"}).interval, 2);
  assert.equal(parseOptions({window:"24h",remaining:true}).remaining, true);
  const monitor = new Monitor({appendLine() {}});
  assert.equal(monitor.options.remaining, true);
  const messages = [];
  let handler;
  const view = {
    visible: true,
    onDidDispose() {},
    onDidChangeVisibility() {},
    webview: {
      options: {},
      html: "",
      onDidReceiveMessage: callback => {handler = callback;},
      postMessage: message => {messages.push(message);return Promise.resolve(true);},
    },
  };
  try {
    monitor.options = {interval:0.5, window:"24h", offline:true, remaining:true};
    await monitor.resolveWebviewView(view);
    assert.ok(view.webview.html.includes("acquireVsCodeApi"));
    assert.ok(view.webview.html.includes("Content-Security-Policy"));
    assert.ok(view.webview.options.enableScripts);
    let result;
    for (let attempt=0;attempt<40;attempt++) {
      await handler({type:"usage-request",id:1,route:"snapshot"});
      result=messages.at(-1);
      if (Array.isArray(result.json.gpu?.gpus) || result.json.gpu_error) break;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    assert.equal(result.ok,true);
    assert.equal(result.json.providers.length,2);
    if (result.json.gpu) assert.ok(Array.isArray(result.json.gpu.gpus));
    else assert.equal(typeof result.json.gpu_error,"string");
    assert.equal(result.json.window,"24h");
    assert.equal(result.json.remaining,true);
    await monitor.open({...monitor.options, remaining:false});
    await handler({type:"usage-request",id:4,route:"snapshot"});
    assert.equal(messages.at(-1).json.remaining,false);
    const previous = messages.length;
    await handler({type:"usage-request",id:2,route:"__proto__"});
    assert.equal(messages.length,previous);
    await handler({type:"usage-request",id:3,route:"refresh"});
    assert.equal(messages.at(-1).ok,true);
    await monitor.open();
    assert.deepEqual(commands.slice(-2),["usageDashboard.monitor.focus","workbench.action.terminal.focus"]);
    await handler({type:"usage-terminal"});
    assert.equal(commands.at(-1),"workbench.action.terminal.focus");
    assert.equal(notifications.length,0);
  } finally { monitor.dispose(); }
});
