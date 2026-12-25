import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { homedir } from 'node:os';
import { delimiter, join, resolve } from 'node:path';
const env = { ...process.env, UNIACTION_DEV_TOKEN: randomBytes(32).toString('hex'), UNIACTION_PORT: '19422', UNIACTION_DATA_DIR: resolve('.runtime/web'), PATH: join(process.env.CARGO_HOME || join(homedir(), '.cargo'), 'bin') + delimiter + (process.env.PATH ?? '') };
const children = [];
const server = spawn('cargo', ['run', '--manifest-path', 'src-tauri/Cargo.toml', '--no-default-features', '--bin', 'uniaction-server'], { env, stdio: 'inherit' });children.push(server);
const vite = spawn(process.execPath, ['node_modules/vite/bin/vite.js', '--host', '127.0.0.1'], { env, stdio: 'inherit' });children.push(vite);
function stop() { for (const c of children) c.kill('SIGINT'); }
process.on('SIGINT', stop);process.on('SIGTERM', stop);
for (const child of children) { child.on('error', e => { console.error(e.message);stop();process.exitCode = 1; });child.on('exit', code => { if (code) { stop();process.exitCode = code; } }); }
