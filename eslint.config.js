import js from "@eslint/js";
import globals from "globals";
import tseslint from "typescript-eslint";
import reactHooks from "eslint-plugin-react-hooks";
import reactRefresh from "eslint-plugin-react-refresh";
import { plugin as shadcn } from "@shadcn/lint";

const failureRules = [
  {
    selector:
      "CallExpression[callee.name='String'][arguments.0.type='Identifier'][arguments.0.name=/^(reason|error|err|e|cause|failure|caught)$/]",
    message:
      "Raw failure text reaches people. Use describeFailure(reason, action) or failureText(reason, action) from lib/api/describe-failure.ts; the raw text belongs under Details.",
  },
  {
    selector:
      "TemplateLiteral > MemberExpression[property.name='message'][object.type='CallExpression'][object.callee.name='toFailure']",
    message:
      "Raw failure text reaches people. Use describeFailure(reason, action) or failureText(reason, action) from lib/api/describe-failure.ts; the raw text belongs under Details.",
  },
];
const nativeTitle = {
  selector:
    "JSXOpeningElement[name.type='JSXIdentifier'][name.name=/^[a-z]/] > JSXAttribute[name.name='title']",
  message:
    "Use Tooltip from components/ui/tooltip (or IconButton's label) instead of a native title attribute.",
};
export default tseslint.config(
  {
    ignores: [
      "**/dist/**",
      "apps/design-system/coverage/**",
      "apps/design-system/storybook-static/**",
      "**/src-tauri/**",
      "target/**",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["apps/desktop/**/*.{ts,tsx}", "apps/design-system/**/*.{ts,tsx}"],
    languageOptions: { globals: globals.browser },
    plugins: { "react-hooks": reactHooks, "react-refresh": reactRefresh },
    rules: {
      ...reactHooks.configs.recommended.rules,
      "@typescript-eslint/no-explicit-any": "error",
      "react-refresh/only-export-components": [
        "error",
        // lazyView wraps a component, as memo does.
        { allowConstantExport: true, extraHOCs: ["lazyView"] },
      ],
    },
  },
  {
    // Error language (DESIGN.md section 12): raw failure text never reaches
    // people. Describe it with describeFailure(reason, action) and keep the
    // raw text under Details (FailureAlert, FailureDetails).
    files: ["apps/desktop/src/**/*.{ts,tsx}", "apps/design-system/**/*.ts"],
    ignores: [
      "**/*.test.{ts,tsx}",
      "apps/desktop/src/lib/api/bridge-failure.ts",
    ],
    rules: {
      "no-restricted-syntax": ["error", ...failureRules],
    },
  },
  {
    // ADR 0013: workspace reads live behind lib/workspace-reads, the only code
    // that knows which cache is underneath. Views use its hooks, not TanStack.
    files: ["apps/desktop/src/**/*.{ts,tsx}"],
    ignores: ["apps/desktop/src/lib/workspace-reads/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tanstack/react-query",
              message:
                "Read through lib/workspace-reads (useRead, usePagedRead, useWrote); only that module imports @tanstack/react-query.",
            },
            {
              name: "@tanstack/query-core",
              message:
                "Read through lib/workspace-reads (useRead, usePagedRead, useWrote); only that module imports TanStack Query.",
            },
          ],
        },
      ],
    },
  },
  {
    files: ["apps/chat-bridge-claude/**/*.{ts,mjs}"],
    languageOptions: { globals: globals.node },
    rules: { "@typescript-eslint/no-explicit-any": "error" },
  },
  {
    // Design-system rules (DESIGN.md section 11). Findings that predate them
    // are held in apps/desktop/eslint-suppressions.json, which only shrinks.
    files: ["apps/desktop/src/**/*.tsx", "apps/design-system/**/*.tsx"],
    ignores: ["**/*.test.tsx"],
    plugins: { shadcn },
    settings: {
      shadcn: { note: "Follow docs/agents/ui.md and DESIGN.md section 11." },
    },
    rules: {
      "shadcn/no-raw-colors": "error",
      "shadcn/no-arbitrary-values": "error",
      "shadcn/no-restyle": ["error", { allow: ["layout"] }],
      "shadcn/require-static-classes": "error",
      // DESIGN.md section 4: native title tooltips are drawn by the OS in the
      // wrong theme and never reach the keyboard. Component props named
      // `title` (DialogShell, EmptyState) are unaffected.
      "no-restricted-syntax": ["error", nativeTitle],
    },
  },
  {
    // Flat config replaces no-restricted-syntax as a whole. Keep both checks
    // on Catalog UI, including stories beside the production components.
    files: ["apps/design-system/**/*.tsx", "apps/desktop/src/**/*.stories.tsx"],
    ignores: ["**/*.test.tsx"],
    rules: { "no-restricted-syntax": ["error", ...failureRules, nativeTitle] },
  },
);
