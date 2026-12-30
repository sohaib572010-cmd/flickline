import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import solid from 'eslint-plugin-solid/configs/typescript';
import globals from 'globals';

// Texts people read go through t() (core/i18n), so that every language has them.
const WORDS = '/^(?!\\s*Flickline\\s*$).*[A-Za-z]{2}.*[a-z]/s';
const untranslated = [
  { selector: `JSXText[value=${WORDS}]`, message: 'Wrap texts in t().' },
  {
    selector: `JSXAttribute[name.name=/^(aria-label|title|placeholder|label|hint)$/] > Literal[value=/^[A-Z][a-z]+ |^(?!Enter$)[A-Z][a-z]{3,}$/]`,
    message: 'Wrap texts in t().',
  },
  {
    selector: `CallExpression[callee.name=/^(toast|askText|askConfirm|askChoice)$/] > :matches(Literal[value=${WORDS}], TemplateLiteral).arguments:first-child`,
    message: 'Wrap texts in t().',
  },
];

export default tseslint.config(
  {
    ignores: [
      'dist',
      'dist-mock',
      'dist-bench',
      'src/core/wasm/**',
      'src/core/ipc/bindings.ts',
      'src/core/ipc/model.ts',
    ],
  },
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
      'solid/reactivity': ['warn', { customReactiveFunctions: ['gesture', 'scrub'] }],
      // The mirror store is normalized into id-keyed records (PLAN §15) and
      // `delete` inside `produce` is how keys are removed from a Solid store.
      '@typescript-eslint/no-dynamic-delete': 'off',
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_', varsIgnorePattern: '^_' }],
    },
  },
  {
    // Continuous edits go through `core/live`: one path that is smooth, cancellable and one undo step.
    files: ['src/features/**/*.{ts,tsx}', 'src/components/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: 'Identifier[name=/^(beginTxn|commitTxn|rafThrottle|beginTransaction|commitTransaction)$/]',
          message: 'Use beginLive/burstLive from core/live for continuous edits.',
        },
        ...untranslated,
      ],
    },
  },
  { files: ['src/{app,core}/**/*.{ts,tsx}'], rules: { 'no-restricted-syntax': ['error', ...untranslated] } },
  {
    // ESLint's no-unassigned-vars does not understand Solid's `let el!: T; <div ref={el}>`.
    files: ['**/*.tsx'],
    rules: { 'no-unassigned-vars': 'off' },
  },
);
