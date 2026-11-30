/// <reference types="node" />
// The Tauri command surface is hand-written on both sides (ADR-0017): every
// command the UI invokes must be registered by src-tauri, with matching names.
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const read = (rel: string): string => readFileSync(resolve(import.meta.dirname, rel), 'utf8');

describe('IPC contract', () => {
  const ts = read('../src/core/ipc/tauri.ts');
  const main = read('../../src-tauri/src/main.rs');
  const commands = read('../../src-tauri/src/commands.rs');
  const invoked = [...ts.matchAll(/invoke(?:<[^>]*>)?\('([a-z_]+)'/g)].map((m) => m[1] ?? '');
  const registered = [...main.matchAll(/commands::([a-z_]+),/g)].map((m) => m[1] ?? '');

  it('finds the command lists', () => {
    expect(invoked.length).toBeGreaterThan(25);
    expect(registered.length).toBeGreaterThanOrEqual(invoked.length);
  });

  it('registers every command the UI invokes', () => {
    const missing = invoked.filter((c) => !registered.includes(c));
    expect(missing).toEqual([]);
  });

  it('defines every registered command', () => {
    const undefinedCmds = registered.filter((c) => !new RegExp(`pub (async )?fn ${c}\\(`).test(commands));
    expect(undefinedCmds).toEqual([]);
  });

  it('uses the custom schemes served by src-tauri', () => {
    const protocols = [...main.matchAll(/register_asynchronous_uri_scheme_protocol\("([a-z-]+)"/g)].map((m) => m[1]);
    for (const scheme of ['cl-frame', 'cl-media']) {
      expect(protocols).toContain(scheme);
      expect(ts).toContain(`'${scheme}'`);
    }
  });
});
