import { posix } from "node:path";
import ts from "typescript";

export const desktop = "apps/desktop/src/";
export const ui = desktop + "components/ui/";
export const catalog = "apps/design-system/";
export const isTest = (path) => /\.test\.tsx?$/.test(path);
export const isStory = (path) => path.endsWith(".stories.tsx");

function resolveModule(source, specifier, files) {
  const reference = specifier.split("?")[0];
  const base = reference.startsWith("@/")
    ? desktop + reference.slice(2)
    : reference.startsWith(".")
      ? posix.join(posix.dirname(source), reference)
      : null;
  if (!base) return null;
  return [
    base,
    base + ".ts",
    base + ".tsx",
    base + "/index.ts",
    base + "/index.tsx",
  ].find((candidate) => files.has(candidate));
}

function exported(node) {
  return node.modifiers?.some(
    ({ kind }) => kind === ts.SyntaxKind.ExportKeyword,
  );
}

function isComponent(node, file) {
  if (ts.isVariableDeclaration(node)) {
    const initializer = node.initializer;
    if (!initializer) return false;
    return (
      ts.isArrowFunction(initializer) ||
      ts.isFunctionExpression(initializer) ||
      (ts.isCallExpression(initializer) &&
        /(?:^|\.)(?:forwardRef|memo|styled)$/.test(
          initializer.expression.getText(file),
        ))
    );
  }
  return ts.isFunctionDeclaration(node) || ts.isClassDeclaration(node);
}

export function scanModule(source, text, files) {
  const file = ts.createSourceFile(source, text, ts.ScriptTarget.Latest);
  const edges = [];
  const imported = new Map();
  const reexports = [];
  const locals = new Map();
  const parts = new Map();
  const usages = new Map();
  const variants = new Map();
  let rendersJsx = false;

  for (const statement of file.statements) {
    if (ts.isImportDeclaration(statement)) {
      const clause = statement.importClause;
      if (clause?.isTypeOnly) continue;
      const specifier = statement.moduleSpecifier.text;
      const from = resolveModule(source, specifier, files);
      const bindings = clause?.namedBindings;
      const names = new Map();
      if (clause?.name) names.set(clause.name.text, "default");
      if (bindings && ts.isNamespaceImport(bindings))
        names.set(bindings.name.text, "*");
      if (bindings && ts.isNamedImports(bindings)) {
        for (const element of bindings.elements)
          if (!element.isTypeOnly)
            names.set(
              element.name.text,
              (element.propertyName ?? element.name).text,
            );
        if (bindings.elements.length && !names.size) continue;
      }
      for (const [local, name] of names)
        imported.set(local, { from: from ?? specifier, imported: name });
      if (from)
        edges.push({ from, kind: "import", names: [...names.values()].sort() });
    }

    const declarations = ts.isVariableStatement(statement)
      ? statement.declarationList.declarations
      : [statement];
    for (const declaration of declarations) {
      if (!isComponent(declaration, file)) continue;
      const name = declaration.name?.getText(file);
      if (name) locals.set(name, declaration);
      if (exported(statement)) {
        const isDefault = statement.modifiers.some(
          ({ kind }) => kind === ts.SyntaxKind.DefaultKeyword,
        );
        if (isDefault || /^[A-Z]/.test(name ?? ""))
          parts.set(isDefault ? "default" : name, name);
      }
    }
  }

  for (const statement of file.statements) {
    if (ts.isExportAssignment(statement) && !statement.isExportEquals) {
      const expression = statement.expression;
      if (ts.isIdentifier(expression) && imported.has(expression.text))
        reexports.push({
          ...imported.get(expression.text),
          exported: "default",
        });
      else if (
        ts.isArrowFunction(expression) ||
        ts.isFunctionExpression(expression) ||
        locals.has(expression.getText(file))
      )
        parts.set("default", expression.getText(file));
    }
    if (!ts.isExportDeclaration(statement) || statement.isTypeOnly) continue;
    const specifier = statement.moduleSpecifier?.text;
    const from = specifier && resolveModule(source, specifier, files);
    const clause = statement.exportClause;
    const names = [];
    if (!clause || ts.isNamespaceExport(clause)) {
      if (specifier) {
        names.push("*");
        reexports.push({
          from: from ?? specifier,
          imported: "*",
          exported: clause?.name.text ?? "*",
        });
      }
    } else {
      for (const element of clause.elements) {
        if (element.isTypeOnly) continue;
        const local = (element.propertyName ?? element.name).text;
        const name = element.name.text;
        if (specifier) {
          names.push(local);
          reexports.push({
            from: from ?? specifier,
            imported: local,
            exported: name,
          });
        } else if (imported.has(local)) {
          reexports.push({ ...imported.get(local), exported: name });
        } else if (
          (/^[A-Z]/.test(name) || name === "default") &&
          locals.has(local)
        ) {
          parts.set(name, local);
        }
      }
    }
    if (from && names.length) edges.push({ from, kind: "re-export", names });
  }

  function recordVariants(prop, options) {
    if (options.length)
      variants.set(prop, [
        ...new Set([...(variants.get(prop) ?? []), ...options]),
      ]);
  }

  function visit(node) {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    if (ts.isIdentifier(node))
      usages.set(node.text, (usages.get(node.text) ?? 0) + 1);
    if (
      ts.isJsxElement(node) ||
      ts.isJsxSelfClosingElement(node) ||
      ts.isJsxFragment(node)
    )
      rendersJsx = true;
    if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments[0] &&
      ts.isStringLiteralLike(node.arguments[0])
    ) {
      const from = resolveModule(source, node.arguments[0].text, files);
      if (from) edges.push({ from, kind: "dynamic import", names: ["*"] });
    }
    if (
      ts.isPropertySignature(node) &&
      node.type &&
      /^(variant|size|tone|appearance|placement|orientation|side|align|density|mode)$/.test(
        node.name.getText(file),
      )
    ) {
      const types = ts.isUnionTypeNode(node.type)
        ? node.type.types
        : [node.type];
      const options = types
        .filter(ts.isLiteralTypeNode)
        .map((type) => type.literal.getText(file));
      recordVariants(node.name.getText(file), options);
    }
    if (
      ts.isPropertyAssignment(node) &&
      node.name.getText(file) === "variants" &&
      ts.isObjectLiteralExpression(node.initializer)
    ) {
      for (const property of node.initializer.properties)
        if (
          ts.isPropertyAssignment(property) &&
          ts.isObjectLiteralExpression(property.initializer)
        )
          recordVariants(
            property.name.getText(file),
            property.initializer.properties
              .filter(ts.isPropertyAssignment)
              .map((value) => value.name.getText(file)),
          );
    }
    ts.forEachChild(node, visit);
  }
  visit(file);
  return {
    edges,
    parts: [...parts.keys()].sort(),
    internal: [...parts]
      .filter(([, name]) => (usages.get(name) ?? 0) > 1)
      .map(([name]) => name)
      .sort(),
    reexports,
    rendersJsx,
    variants: [...variants].map(([prop, values]) => ({ prop, values })),
  };
}

export function buildGraph(files) {
  const modules = new Map();
  const consumers = new Map();
  for (const [source, text] of files) {
    if (/\.tsx?$/.test(source))
      modules.set(source, scanModule(source, text, files));
    if (source.endsWith(".css")) {
      const edges = [...text.matchAll(/@import\s+["']([^"']+)["']/g)]
        .map((match) => resolveModule(source, match[1], files))
        .filter(Boolean)
        .map((from) => ({ from, kind: "import", names: [] }));
      modules.set(source, { edges });
    }
  }
  for (const [source, module] of modules) {
    for (const edge of module.edges) {
      const importers = consumers.get(edge.from) ?? [];
      importers.push({ source, kind: edge.kind, names: edge.names });
      consumers.set(edge.from, importers);
    }
  }
  return { modules, consumers };
}

export function trace(paths, next) {
  const seen = new Set(paths);
  for (const path of seen) for (const related of next(path)) seen.add(related);
  return seen;
}
