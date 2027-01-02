#!/usr/bin/env node
// `fino FILE [ARGUMENT...]`, `fino -e CODE` and `fino check FILE` with the WebAssembly build,
// for the tests. The working directory is copied into the module's memory
// before the run, and its changes are copied back after it.
import { chmodSync, lstatSync, mkdirSync, readFileSync, readdirSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import createFino from './fino-playground.js';
import { load } from './fino.mjs';

const { FS, run } = await load(createFino);
const work = process.cwd();

function copyIn(path) {
  const stat = lstatSync(path);
  if (stat.isSymbolicLink()) {
    FS.symlink(readlinkSync(path), path);
    return;
  }
  if (stat.isDirectory()) {
    FS.mkdirTree(path);
    for (const name of readdirSync(path)) copyIn(join(path, name));
  } else {
    FS.writeFile(path, readFileSync(path));
  }
  FS.chmod(path, stat.mode & 0o777);
  FS.utime(path, stat.atimeMs, stat.mtimeMs);
}

function copyOut(path) {
  const stat = FS.lstat(path);
  const old = lstatSync(path, { throwIfNoEntry: false });
  if (FS.isLink(stat.mode)) {
    const target = FS.readlink(path);
    if (old?.isSymbolicLink() && readlinkSync(path) === target) return;
    rmSync(path, { recursive: true, force: true });
    symlinkSync(target, path);
  } else if (FS.isDir(stat.mode)) {
    if (!old?.isDirectory()) {
      rmSync(path, { force: true });
      mkdirSync(path);
    }
    const names = FS.readdir(path).filter((name) => name !== '.' && name !== '..');
    for (const name of readdirSync(path)) {
      if (!names.includes(name)) rmSync(join(path, name), { recursive: true });
    }
    for (const name of names) copyOut(join(path, name));
    if (!old?.isDirectory() || ((old.mode ^ stat.mode) & 0o777) !== 0) chmodSync(path, stat.mode & 0o777);
  } else {
    const content = FS.readFile(path);
    const mode = stat.mode & 0o777;
    if (old && !old.isFile()) rmSync(path, { recursive: true });
    const same = old?.isFile() && old.size === content.length && readFileSync(path).equals(content);
    if (!same) {
      if (old?.isFile()) chmodSync(path, mode | 0o600);
      writeFileSync(path, content);
    }
    if (!same || (old.mode & 0o777) !== mode) chmodSync(path, mode);
  }
}

const args = process.argv.slice(2);
const check = args[0] === 'check';
if (check) args.shift();
const inline = args[0] === '-e';
if (inline) args.shift();
const path = inline ? '/inline.luau' : args[0];
const code = args.shift();
copyIn(work);
const script = resolve(path);
if (inline) {
  FS.writeFile(path, code);
} else if (!FS.analyzePath(script).exists) {
  FS.mkdirTree(dirname(script));
  FS.writeFile(script, readFileSync(script));
}
FS.chdir(work);
const input = [];
if (!process.stdin.isTTY) for await (const chunk of process.stdin) input.push(chunk);
const status = run(
  {
    path,
    args,
    check,
    env: process.env,
    stdin: Buffer.concat(input),
    timeout: Number(process.env.FINO_PLAYGROUND_TIMEOUT ?? 30),
  },
  (stream, bytes) => writeFileSync(stream === 'stdout' ? 1 : 2, bytes),
);
// Only a run can change files, and only what it changed is written.
if (!check) copyOut(work);
process.exitCode = status;
