"use strict";

const vscode = require("vscode");
const {spawn} = require("node:child_process");
const {createInterface} = require("node:readline");
const {homedir} = require("node:os");
const http = require("node:http");
const net = require("node:net");
const fs = require("node:fs");
const path = require("node:path");
const {randomBytes} = require("node:crypto");

function parseOptions(value) {
  const interval = Number(value.interval || 2);
  return {
    interval: Number.isFinite(interval) && interval >= 0.5 ? interval : 2,
    window: ["5h", "24h", "7d"].includes(value.window) ? value.window : "5h",
    remaining: value.remaining === true,
    offline: value.offline === true,
  };
}
function registerBridge(context, monitor, output) {
  const directory = path.join(homedir(), ".cache", "usage-dashboard", "vscode");
  fs.mkdirSync(directory, {recursive:true, mode:0o700});
  fs.chmodSync(directory, 0o700);
  const id = process.pid + "-" + randomBytes(4).toString("hex");
  const runtime = process.env.XDG_RUNTIME_DIR || require("node:os").tmpdir();
  const socketPath = path.join(runtime, "usage-vscode-" + id + ".sock");
  const descriptor = path.join(directory, id + ".json");
  const server = net.createServer(connection => {
    let input = "";
    connection.setTimeout(15000, () => connection.destroy());
    connection.on("error", () => {});
    connection.on("data", chunk => {
      input += chunk.toString("utf8");
      if (input.length > 4096) { connection.destroy(); return; }
      if (!input.includes("\n")) return;
      connection.removeAllListeners("data");
      let message;
      try { message = JSON.parse(input.split("\n")[0]); }
      catch { connection.end(JSON.stringify({ok:false,error:"Invalid monitor request"}) + "\n"); return; }
      if (!message || typeof message !== "object" || message.type !== "open") { connection.end(JSON.stringify({ok:false,error:"Unknown monitor request"}) + "\n"); return; }
      monitor.open(parseOptions(message)).then(() => {
        connection.end(JSON.stringify({ok:true}) + "\n");
      }).catch(error => {
        connection.end(JSON.stringify({ok:false,error:error.message}) + "\n");
      });
    });
  });
  server.on("error", error => output.appendLine("Terminal bridge error: " + error.message));
  server.listen(socketPath, () => {
    fs.chmodSync(socketPath, 0o600);
    const folders = (vscode.workspace.workspaceFolders || []).map(folder => folder.uri.fsPath);
    fs.writeFileSync(descriptor, JSON.stringify({socket:socketPath,folders,created:Date.now()}), {mode:0o600});
    output.appendLine("Terminal bridge ready.");
  });
  context.subscriptions.push({dispose() {
    server.close();
    fs.rmSync(descriptor, {force:true});
    fs.rmSync(socketPath, {force:true});
  }});
}

class Monitor {
  constructor(output) {
    this.output = output;
    this.options = {interval: 2, window: "5h", remaining: false, offline: false};
    this.child = null;
    this.view = null;
    this.starting = null;
    this.base = null;
  }

  stop() {
    if (this.child) this.child.kill();
    this.child = null;
    this.base = null;
    this.starting = null;
  }

  async start() {
    if (this.base) return;
    if (this.starting) return this.starting;
    this.starting = new Promise((resolve, reject) => {
      const configured = vscode.workspace.getConfiguration("usageDashboard").get("executable", "~/.local/bin/usage");
      const executable = configured.replace(/^~(?=\/|$)/, homedir());
      const args = ["--serve", "-i", String(this.options.interval), "-w", this.options.window];
      if (this.options.remaining) args.push("--left");
      if (this.options.offline) args.push("--offline");
      const child = spawn(executable, args, {stdio: ["ignore", "pipe", "ignore"]});
      this.child = child;
      const lines = createInterface({input: child.stdout});
      const timer = setTimeout(() => {
        child.kill();
        reject(new Error("Usage backend startup timed out."));
      }, 10000);
      child.once("error", error => {
        clearTimeout(timer);
        reject(new Error("Unable to start usage. Set Usage Dashboard: Executable to its full path. " + error.code));
      });
      child.once("exit", () => {
        clearTimeout(timer);
        if (!this.base) reject(new Error("Usage backend exited before starting."));
        if (this.child === child) {
          this.child = null;
          this.base = null;
          this.starting = null;
        }
      });
      lines.once("line", line => {
        clearTimeout(timer);
        if (!/^http:\/\/127\.0\.0\.1:[0-9]+\/[a-f0-9]{48}\/$/.test(line)) {
          child.kill();
          reject(new Error("Usage backend returned an invalid local address."));
          return;
        }
        this.base = line;
        this.output.appendLine("Backend ready.");
        resolve();
      });
    });
    try { await this.starting; }
    catch (error) { this.stop(); throw error; }
  }

  request(route, method = "GET") {
    return new Promise((resolve, reject) => {
      if (!this.base) { reject(new Error("Usage backend is stopped.")); return; }
      const request = http.request(new URL(route, this.base), {method, timeout: 4000}, response => {
        const chunks = [];
        let size = 0;
        response.on("data", chunk => {
          size += chunk.length;
          if (size > 1048576) request.destroy(new Error("Usage response exceeded its size limit."));
          else chunks.push(chunk);
        });
        response.on("end", () => {
          if (response.statusCode < 200 || response.statusCode >= 300) {
            reject(new Error("Usage backend HTTP " + response.statusCode));
          } else resolve(Buffer.concat(chunks).toString("utf8"));
        });
        response.on("error", reject);
      });
      request.once("timeout", () => request.destroy(new Error("Usage backend request timed out.")));
      request.once("error", reject);
      request.end();
    });
  }

  async load() {
    if (!this.view) return;
    await this.start();
    const html = await this.request("");
    if (this.view) {
      this.view.webview.html = html.replace("<head>", "<head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline';\">");
      this.output.appendLine("Sidebar ready.");
    }
  }

  resolveWebviewView(view) {
    this.view = view;
    view.webview.options = {enableScripts: true, localResourceRoots: []};
    view.onDidDispose(() => { this.view = null; this.stop(); });
    view.onDidChangeVisibility(() => {
      if (view.visible && !this.child) this.load().catch(error => vscode.window.showErrorMessage(error.message));
    });
    view.webview.onDidReceiveMessage(async message => {
      if (message && message.type === "usage-terminal") {
        await vscode.commands.executeCommand("workbench.action.terminal.focus");
        return;
      }
      if (!message || message.type !== "usage-request" || !Number.isSafeInteger(message.id)) return;
      const routes = {snapshot: ["api/snapshot", "GET"], refresh: ["api/refresh", "POST"]};
      if (!["snapshot", "refresh"].includes(message.route)) return;
      const route = routes[message.route];
      try {
        await this.start();
        const json = JSON.parse(await this.request(route[0], route[1]));
        if (this.view === view) view.webview.postMessage({type: "usage-response", id: message.id, ok: true, json});
      } catch (error) {
        if (this.view === view) view.webview.postMessage({type: "usage-response", id: message.id, ok: false, error: error.message});
      }
    });
    return this.load().catch(error => vscode.window.showErrorMessage(error.message));
  }

  async open(options) {
    if (options && JSON.stringify(options) !== JSON.stringify(this.options)) {
      this.stop();
      this.options = options;
      if (this.view) await this.load();
    }
    await vscode.commands.executeCommand("usageDashboard.monitor.focus");
    await vscode.commands.executeCommand("workbench.action.terminal.focus");
    this.output.appendLine("Monitor shown beside the terminal.");
  }

  dispose() { this.stop(); }
}

function activate(context) {
  const output = vscode.window.createOutputChannel("Usage Dashboard", {log: true});
  const monitor = new Monitor(output);
  context.subscriptions.push(output, monitor);
  context.subscriptions.push(vscode.window.registerWebviewViewProvider("usageDashboard.monitor", monitor, {
    webviewOptions: {retainContextWhenHidden: true},
  }));
  context.subscriptions.push(vscode.commands.registerCommand("usageDashboard.open", () => monitor.open()));
  registerBridge(context, monitor, output);
  output.appendLine("Usage Dashboard activated.");
}

module.exports = {activate, Monitor, parseOptions};
