import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import solid from 'eslint-plugin-solid/configs/typescript';
import globals from 'globals';

export default tseslint.config(
  { ignores: ['dist', 'dist-mock', 'src/core/wasm/**', 'src/core/ipc/bindings.ts', 'src/core/ipc/model.ts'] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  {
    files: ['src/**/*.{ts,tsx}', 'tests/**/*.{ts,tsx}'],
    ...solid,
    languageOptions: {
      globals: { ...globals.browser },
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    rules: {
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/restrict-template-expressions': ['error', { allowNumber: true }],
      '@typescript-eslint/no-confusing-void-expression': 'off',
      '@typescript-eslint/no-non-null-assertion': 'error',
      '@typescript-eslint/no-unnecessary-condition': 'off',
      // Callback-taking helpers whose arguments only run in event handlers.
      'solid/reactivity': ['warn', { customReactiveFunctions: ['gesture', 'rafThrottle'] }],
      // The mirror store is normalized into id-keyed records (PLAN §15) and
      // `delete` inside `produce` is how keys are removed from a Solid store.
      '@typescript-eslint/no-dynamic-delete': 'off',
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }],
    },
  },
  {
    // ESLint's no-unassigned-vars does not understand Solid's `let el!: T; <div ref={el}>`.
    files: ['**/*.tsx'],
    rules: { 'no-unassigned-vars': 'off' },
  },
);
