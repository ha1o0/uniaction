import assert from 'node:assert/strict';
import { spawn, execFile } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { access, copyFile, mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { promisify } from 'node:util';

const exec = promisify(execFile);
const workspace = resolve(import.meta.dirname, '..');
await exec(process.execPath, ['scripts/with-rust.mjs', 'cargo', 'build', '--manifest-path', 'src-tauri/Cargo.toml', '--no-default-features', '--bin', 'uniaction-server'], { cwd: workspace, windowsHide: true });
const fixture = await mkdtemp(join(tmpdir(), 'uniaction-server-check-'));
const binary = join(fixture, process.platform === 'win32' ? 'uniaction-server.exe' : 'uniaction-server');
const env = { ...process.env, UNIACTION_DEV_TOKEN: randomBytes(32).toString('hex'), UNIACTION_PORT: '0', UNIACTION_DATA_DIR: join(fixture, 'state') };
delete env.UNIACTION_DIST;
let server;
try {
  await copyFile(join(workspace, 'src-tauri/target/debug', basename(binary)), binary);
  await mkdir(join(fixture, '_up_/dist'), { recursive: true });
  const html = '<!doctype html><title>Packaged Uniaction frontend fixture</title>';
  await writeFile(join(fixture, '_up_/dist/index.html'), html);
  server = spawn(binary, [], { cwd: fixture, env, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  let serverError = '';
  server.stderr.on('data', chunk => { serverError += chunk; });
  const url = await new Promise((resolveUrl, reject) => {
    const timer = setTimeout(() => reject(new Error('Server startup timed out')), 15000);
    server.once('error', error => { clearTimeout(timer); reject(error); });
    server.once('exit', () => { clearTimeout(timer); reject(new Error('Server exited before ready: ' + serverError)); });
    server.stdout.on('data', chunk => {
      output += chunk;
      const match = output.match(/Uniaction server: (http:[/][/]127[.]0[.]0[.]1:[0-9]+)/);
      if (match) { clearTimeout(timer); resolveUrl(match[1]); }
    });
  });
  assert.equal(await fetch(url).then(response => response.text()), html, 'Standalone server must use its packaged frontend');
  async function invoke(operation, args = {}) {
    const response = await fetch(url + '/api/execute', { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + env.UNIACTION_DEV_TOKEN }, body: JSON.stringify({ operation, args }), signal: AbortSignal.timeout(10000) });
    const result = await response.json();
    assert.equal(response.ok, true, result.error);
    return result.result;
  }
  const task = await invoke('save_local_task', { task: { name: 'Read-only connection check', cwd: fixture, command: process.platform === 'win32' ? 'ping -n 30 127.0.0.1 >nul' : 'sleep 30', artifactGlobs: [] } });
  const run = await invoke('start_local_task', { id: task.id });
  const connectionEnv = { ...env, UNIACTION_PORT: new URL(url).port };
  const connection = JSON.parse((await exec(binary, ['--print-connection'], { env: connectionEnv, windowsHide: true })).stdout);
  assert.equal(connection.url, url, 'Connection output must respect the configured port');
  assert.ok(connection.sessionToken === env.UNIACTION_DEV_TOKEN, 'Connection token mismatch');
  const snapshot = await invoke('snapshot');
  assert.equal(snapshot.runs.find(item => item.id === run.id)?.status, 'running', 'Reading connection details must preserve active run state');
  const untouched = join(fixture, 'uncreated-state');
  await exec(binary, ['--print-connection'], { env: { ...connectionEnv, UNIACTION_DATA_DIR: untouched }, windowsHide: true });
  await assert.rejects(access(untouched), { code: 'ENOENT' });
  await invoke('run_action', { runId: run.id, action: 'cancel' });
  const deadline = Date.now() + 10000;
  while ((await invoke('snapshot')).runs.find(item => item.id === run.id)?.status !== 'cancelled') {
    assert.ok(Date.now() < deadline, 'Fixture process did not stop');
    await new Promise(resolveWait => setTimeout(resolveWait, 25));
  }
  console.log('Standalone server passed: packaged frontend, custom port, read-only connection query, active run preservation and cancellation.');
} finally {
  if (server && server.exitCode === null && server.signalCode === null) {
    const exited = once(server, 'exit');
    server.kill('SIGINT');
    await exited;
  }
  assert.equal(dirname(resolve(fixture)), resolve(tmpdir()));
  assert.ok(basename(fixture).startsWith('uniaction-server-check-'));
  await rm(fixture, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
}
