import { describe, expect, it } from 'vitest';
import { applyResult, clipsOf, loadSnapshot, project, trackList } from '../src/core/store/project';
import type { ApplyResult, Project } from '../src/core/ipc/model';
import { decodePacket } from '../src/core/ipc/tauri';
import { formatSrt, parseCaptions } from '../src/core/captions';

const base = (): Project => ({
  schema: 1,
  id: 'p',
  name: 'P',
  settings: {
    canvas: { width: 1920, height: 1080, preset: 'original' },
    fps: { num: 30, den: 1 },
  } as Project['settings'],
  media: {},
  timeline: {
    tracks: [
      { id: 'm', kind: 'video', isMain: true, name: null, locked: false, hidden: false, muted: false, clips: [] },
    ],
    markers: [],
    groups: [],
  },
  presets: [],
});

describe('project mirror store', () => {
  it('applies patches in order and detects gaps', () => {
    loadSnapshot(base());
    const clip = {
      id: 'c1',
      name: 'x',
      start: 0,
      duration: 10,
      enabled: true,
      kind: { type: 'text' },
      transitionOut: null,
      link: null,
      attachedTo: null,
    } as unknown as Parameters<typeof applyResult>[0]['changes'][number];
    const r1 = {
      rev: 1,
      changes: [
        { type: 'clipUpsert', trackId: 'm', clip },
        {
          type: 'trackUpsert',
          track: { id: 'm', kind: 'video', isMain: true, name: null, locked: false, hidden: false, muted: false },
          clipIds: ['c1'],
        },
      ],
      dirty: { all: false, ranges: [] },
      undoLabel: 'Add clip',
      redoLabel: null,
    } as unknown as ApplyResult;
    expect(applyResult(r1)).toBe(true);
    expect(clipsOf('m').map((c) => c.id)).toEqual(['c1']);
    expect(project.undoLabel).toBe('Add clip');
    const gap = { ...r1, rev: 5, changes: [] } as ApplyResult;
    expect(applyResult(gap)).toBe(false);
    const r2 = {
      rev: 2,
      changes: [
        { type: 'clipRemove', id: 'c1' },
        {
          type: 'trackUpsert',
          track: { id: 'm', kind: 'video', isMain: true, name: null, locked: false, hidden: false, muted: false },
          clipIds: [],
        },
      ],
      dirty: { all: false, ranges: [] },
      undoLabel: 'Delete',
      redoLabel: null,
    } as unknown as ApplyResult;
    expect(applyResult(r2)).toBe(true);
    expect(clipsOf('m')).toEqual([]);
    expect(trackList()).toHaveLength(1);
  });
});

describe('frame packet decode', () => {
  it('parses the CLF1 header', () => {
    const buf = new ArrayBuffer(48 + 6);
    const v = new DataView(buf);
    v.setUint32(0, 0x31464c43, true);
    v.setUint32(4, 1, true);
    v.setBigUint64(8, 42n, true);
    v.setBigInt64(16, 705600000n, true);
    [4, 2, 8, 4, 1500, 0].forEach((x, i) => v.setUint32(24 + i * 4, x, true));
    const f = decodePacket(buf);
    expect(f).toMatchObject({
      kind: 'i420',
      seq: 42,
      pts: 705600000,
      width: 4,
      height: 2,
      yStride: 8,
      cStride: 4,
      renderUs: 1500,
    });
    expect(decodePacket(new ArrayBuffer(10))).toBeNull();
  });
});

describe('captions', () => {
  it('parses SRT/VTT/LRC and writes SRT', () => {
    const srt =
      '1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <i>world</i>\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\nBye\r\n';
    const cues = parseCaptions(srt, 'srt');
    expect(cues).toHaveLength(2);
    expect(cues[0]?.text).toBe('Hello world');
    expect(parseCaptions(formatSrt(cues), 'srt')).toEqual(cues);
    expect(parseCaptions('WEBVTT\n\n00:01.000 --> 00:02.000 align:start\nHi\n', 'vtt')).toHaveLength(1);
    expect(parseCaptions('[00:01.00]One\n[00:03.50]Two\n', 'lrc')).toHaveLength(2);
  });
});
