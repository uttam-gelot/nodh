#!/usr/bin/env node
// Runs the nodh binary for this system. npm installs only the one platform package
// whose "os" and "cpu" match, as an optional dependency of @uge/nodh. This file
// finds that binary and runs it with the same arguments, input and output.
"use strict";

const { spawn } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const PACKAGES = {
  "darwin arm64": "@uge/nodh-darwin",
  "darwin x64": "@uge/nodh-darwin",
  "linux x64": "@uge/nodh-linux-x64",
  "linux arm64": "@uge/nodh-linux-arm64",
  "win32 x64": "@uge/nodh-win32-x64",
};

function binaryPath() {
  const key = `${process.platform} ${process.arch}`;
  const pkg = PACKAGES[key];
  if (!pkg) {
    fail(`nodh has no build for ${key}. See https://github.com/uttam-gelot/nodh#install`);
  }
  const exe = process.platform === "win32" ? "nodh.exe" : "nodh";
  try {
    return require.resolve(`${pkg}/bin/${exe}`);
  } catch {
    fail(
      `the package ${pkg} is not installed. Install again without --omit=optional ` +
        `or --no-optional: npm install -g @uge/nodh`,
    );
  }
}

function fail(message) {
  process.stderr.write(`nodh: ${message}\n`);
  process.exit(1);
}

const bin = binaryPath();
// npm can drop the execute bit of a file that is not listed under "bin".
if (process.platform !== "win32") {
  try {
    fs.accessSync(bin, fs.constants.X_OK);
  } catch {
    try {
      fs.chmodSync(bin, 0o755);
    } catch {
      // Not ours to change (a global install as another user). The run below
      // then reports the real error.
    }
  }
}

const child = spawn(bin, process.argv.slice(2), { stdio: "inherit" });

// Ctrl+C reaches nodh straight from the terminal, and nodh stops cleanly on it, so
// this process waits instead of dying first. Other stop signals are passed on.
const forward = {
  SIGINT: () => {},
  SIGTERM: () => child.kill("SIGTERM"),
  SIGHUP: () => child.kill("SIGHUP"),
};
for (const [signal, handler] of Object.entries(forward)) {
  process.on(signal, handler);
}

child.on("error", (err) => fail(`cannot run ${path.basename(bin)}: ${err.message}`));
child.on("exit", (code, signal) => {
  if (signal) {
    for (const [name, handler] of Object.entries(forward)) {
      process.off(name, handler);
    }
    process.kill(process.pid, signal);
    return;
  }
  process.exit(code ?? 1);
});
