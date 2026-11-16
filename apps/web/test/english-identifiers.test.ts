import { readdirSync, readFileSync } from "node:fs";
import { basename, join, relative } from "node:path";
import ts from "typescript";
import { expect, test } from "vitest";

const root = join(__dirname, "..");
const spanish = new Set(
  readFileSync(join(__dirname, "spanish-words.txt"), "utf8")
    .split("\n")
    .map((word) => word.trim())
    .filter(Boolean),
);

function files(dir: string): string[] {
  return readdirSync(join(root, dir), { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(root, join(entry.parentPath, entry.name)));
}

function words(name: string): string[] {
  return (name.match(/[A-Z]+(?![a-z])|[A-Z]?[a-z]+|\d+/g) ?? []).map((word) =>
    word.toLowerCase(),
  );
}

function lineOf(text: string, index: number): number {
  return text.slice(0, index).split("\n").length;
}

function findSpanishNames(): string[] {
  const found: string[] = [];
  const check = (file: string, line: number, name: string) => {
    for (const word of words(name)) {
      if (spanish.has(word)) found.push(`${file}:${line} ${word} (${name})`);
    }
  };

  for (const file of files("src")) {
    const text = readFileSync(join(root, file), "utf8");
    if (/\.tsx?$/.test(file)) {
      const source = ts.createSourceFile(
        file,
        text,
        ts.ScriptTarget.Latest,
        true,
        file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
      );
      const visit = (node: ts.Node) => {
        if (ts.isIdentifier(node)) {
          check(file, lineOf(text, node.getStart(source)), node.text);
        }
        ts.forEachChild(node, visit);
      };
      visit(source);
    } else if (file.endsWith(".css")) {
      const css = text
        .replace(/\/\*[\s\S]*?\*\//g, (comment) =>
          comment.replace(/[^\n]/g, " "),
        )
        .replace(/"[^"\n]*"|'[^'\n]*'/g, (quoted) => quoted.replace(/./g, " "));
      for (const match of css.matchAll(/\.(-?[_a-zA-Z][\w-]*)|--([\w-]+)/g)) {
        check(file, lineOf(css, match.index), match[1] ?? match[2]);
      }
    }
  }

  for (const file of [
    ...files("src/components"),
    ...files("src/lib"),
    ...files("scripts"),
  ]) {
    check(file, 0, basename(file));
  }
  return found;
}

test("no Spanish identifiers, classes, tokens or file names", () => {
  expect(findSpanishNames()).toEqual([]);
});
