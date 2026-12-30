/// <reference types="vite/client" />
import { describe, it, expect } from "vitest";
import vi from "./vi.json";
import en from "./en.json";

const SOURCE_FILES = import.meta.glob("../**/*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

function collectLeafEntries(
  obj: Record<string, unknown>,
  prefix = ""
): [string, unknown][] {
  const entries: [string, unknown][] = [];
  for (const [k, v] of Object.entries(obj)) {
    const full = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === "object" && !Array.isArray(v)) {
      entries.push(...collectLeafEntries(v as Record<string, unknown>, full));
    } else {
      entries.push([full, v]);
    }
  }
  return entries.sort((a, b) => a[0].localeCompare(b[0]));
}

describe("i18n parity and completeness (VI / EN)", () => {
  const viEntries = collectLeafEntries(vi);
  const enEntries = collectLeafEntries(en);
  const viKeySet = new Set(viEntries.map(([k]) => k));
  const enKeySet = new Set(enEntries.map(([k]) => k));

  it("keeps identical translation key trees between vi.json and en.json", () => {
    expect(viEntries.map(([k]) => k)).toEqual(enEntries.map(([k]) => k));
  });

  it("has non-empty string values for every translation key", () => {
    const emptyVi = viEntries.filter(([, v]) => typeof v !== "string" || v.trim().length === 0);
    const emptyEn = enEntries.filter(([, v]) => typeof v !== "string" || v.trim().length === 0);
    expect(emptyVi).toEqual([]);
    expect(emptyEn).toEqual([]);
  });

  it("defines every static t('...') key referenced in src/ in both vi.json and en.json", () => {
    const entries = Object.entries(SOURCE_FILES).filter(
      ([filePath]) => !filePath.endsWith(".test.ts") && !filePath.endsWith(".test.tsx")
    );
    expect(entries.length).toBeGreaterThan(10);

    // Matches t("ns.key") or t('ns.key') (excludes dynamic template strings and non-dotted strings)
    const callRegex = /\bt\(\s*["']([a-zA-Z0-9_]+\.[a-zA-Z0-9_.-]+)["']\s*[,)]/g;
    const missingVi: string[] = [];
    const missingEn: string[] = [];

    for (const [filePath, content] of entries) {
      let match: RegExpExecArray | null;
      while ((match = callRegex.exec(content)) !== null) {
        const key = match[1];
        if (key.endsWith(".")) continue;
        if (!viKeySet.has(key)) missingVi.push(`${filePath}: ${key}`);
        if (!enKeySet.has(key)) missingEn.push(`${filePath}: ${key}`);
      }
    }

    expect(missingVi).toEqual([]);
    expect(missingEn).toEqual([]);
  });

  it("contains zero legacy 'Obsidian' or 'Sequoia' brand strings in user-facing translations", () => {
    const legacyVi = viEntries.filter(
      ([, v]) => typeof v === "string" && /\b(obsidian|sequoia)\b/i.test(v)
    );
    const legacyEn = enEntries.filter(
      ([, v]) => typeof v === "string" && /\b(obsidian|sequoia)\b/i.test(v)
    );
    expect(legacyVi).toEqual([]);
    expect(legacyEn).toEqual([]);
  });
});
