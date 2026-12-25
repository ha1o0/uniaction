import { spawn } from 'node:child_process';
import { homedir } from 'node:os';
import { delimiter, join } from 'node:path';
const [tool, ...args] = process.argv.slice(2);
const env = { ...process.env, PATH: join(process.env.CARGO_HOME || join(homedir(), '.cargo'), 'bin') + delimiter + (process.env.PATH ?? '') };
const child = tool === 'tauri' ? spawn(process.execPath, [join(import.meta.dirname, '../node_modules/@tauri-apps/cli/tauri.js'), ...args], { stdio: 'inherit', env }) : spawn(tool, args, { stdio: 'inherit', env });
child.on('error', e => { console.error(e.message);process.exitCode = 1; });
child.on('exit', code => { process.exitCode = code ?? 1; });
