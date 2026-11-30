/* tslint:disable */
/* eslint-disable */

/**
 * A project editor instance.
 */
export class WasmEditor {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Applies a command (JSON) and returns an `ApplyResult` (JSON).
     */
    apply(cmd: string): string;
    beginTransaction(label: string): void;
    commitTransaction(): string;
    /**
     * Evaluates the frame description at `t` flicks (JSON `FrameEval`).
     */
    evaluate(t: number): string;
    /**
     * Creates an editor from a project JSON document.
     */
    static fromJson(json: string): WasmEditor;
    /**
     * Creates an editor for a new empty project.
     */
    static newProject(name: string): WasmEditor;
    redo(): string;
    rev(): number;
    rollbackTransaction(): string;
    snapshot(): string;
    undo(): string;
}

/**
 * Animation presets (JSON `AnimPresetInfo[]`).
 */
export function animPresets(): string;

/**
 * Validates a project document; returns the list of invariant violations.
 */
export function validateProject(json: string): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_wasmeditor_free: (a: number, b: number) => void;
    readonly animPresets: () => [number, number, number, number];
    readonly validateProject: (a: number, b: number) => [number, number, number, number];
    readonly wasmeditor_apply: (a: number, b: number, c: number) => [number, number, number, number];
    readonly wasmeditor_beginTransaction: (a: number, b: number, c: number) => [number, number];
    readonly wasmeditor_commitTransaction: (a: number) => [number, number, number, number];
    readonly wasmeditor_evaluate: (a: number, b: number) => [number, number, number, number];
    readonly wasmeditor_fromJson: (a: number, b: number) => [number, number, number];
    readonly wasmeditor_newProject: (a: number, b: number) => number;
    readonly wasmeditor_redo: (a: number) => [number, number, number, number];
    readonly wasmeditor_rev: (a: number) => number;
    readonly wasmeditor_rollbackTransaction: (a: number) => [number, number, number, number];
    readonly wasmeditor_snapshot: (a: number) => [number, number, number, number];
    readonly wasmeditor_undo: (a: number) => [number, number, number, number];
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
