import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  asRecord,
  count,
  countMap,
  entity,
  first,
  firstBool,
  firstNumber,
  firstString,
  measuredCount,
  objectOr,
  optBool,
  optCounts,
  optNum,
  optStr,
  rows,
} from "@/lib/api-envelope";
import { asList } from "@/lib/http";

const jsonValue = fc.jsonValue();
const jsonOrAbsent = fc.oneof(jsonValue, fc.constant(undefined));
const finiteDouble = fc.double({ noNaN: true, noDefaultInfinity: true });
const jsonDictionary = fc.dictionary(fc.string(), jsonValue);
const countsRecord = fc.dictionary(fc.string(), finiteDouble);

function isRecordValue(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

describe("api-envelope", () => {
  it("every coercion is total over arbitrary JSON and returns its documented shape", () => {
    fc.assert(
      fc.property(jsonValue, (value) => {
        const record = asRecord(value);
        expect(record === null || isRecordValue(record)).toBe(true);

        expect(isRecordValue(objectOr(value))).toBe(true);

        const list = rows(value, ["data"]);
        expect(Array.isArray(list)).toBe(true);
        expect(list.every((row) => row !== null && typeof row === "object")).toBe(true);

        expect(typeof count(value)).toBe("number");

        const measured = measuredCount(value);
        expect(
          measured === null ||
            (typeof measured === "number" && Number.isFinite(measured) && measured >= 0),
        ).toBe(true);

        const text = optStr(value);
        expect(text === null || typeof text === "string").toBe(true);

        const number = optNum(value);
        expect(number === null || (typeof number === "number" && Number.isFinite(number))).toBe(
          true,
        );

        const flag = optBool(value);
        expect(flag === null || typeof flag === "boolean").toBe(true);

        const table = optCounts(value);
        expect(table === null || isRecordValue(table)).toBe(true);

        expect(isRecordValue(countMap(value))).toBe(true);
        expect(typeof firstBool(value, ["enabled"])).toBe("boolean");
      }),
    );
  });

  it("never throws on arbitrary JSON and never turns absent into a value", () => {
    fc.assert(
      fc.property(jsonOrAbsent, (value) => {
        // Every coercer is total: a throw fails the property.
        const record = asRecord(value);
        const text = optStr(value);
        const number = optNum(value);
        const flag = optBool(value);
        const list = asList(value, ["data", "items"]);
        const measured = measuredCount(value);

        // Each reader returns exactly the matching value, or null.
        expect(record).toBe(isRecordValue(value) ? value : null);
        expect(text).toBe(typeof value === "string" ? value : null);
        expect(number).toBe(typeof value === "number" && Number.isFinite(value) ? value : null);
        expect(flag).toBe(typeof value === "boolean" ? value : null);
        expect(measured).toBe(
          typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : null,
        );
        expect(Array.isArray(list)).toBe(true);
        if (Array.isArray(value)) expect(list).toBe(value);
        if (isRecordValue(value) && Array.isArray(value.data)) expect(list).toBe(value.data);

        // Absent is not a measurement: null/undefined stay null (the list stays
        // the documented empty list), never 0, "" or false.
        if (value === null || value === undefined) {
          expect(record).toBeNull();
          expect(text).toBeNull();
          expect(number).toBeNull();
          expect(flag).toBeNull();
          expect(measured).toBeNull();
          expect(list).toEqual([]);
        }
      }),
    );
  });

  it("first preserves the first present value", () => {
    fc.assert(
      fc.property(jsonDictionary, fc.string(), fc.string(), (row, firstKey, secondKey) => {
        fc.pre(firstKey !== secondKey);
        const value = row[firstKey];
        if (value !== null && value !== undefined) {
          expect(first(row, [firstKey])).toBe(value);
          expect(first(row, [firstKey, secondKey])).toBe(value);
        } else {
          // first skips null/undefined by contract ("present and not null").
          expect(first(row, [firstKey])).toBeUndefined();
          expect(first(row, [firstKey, secondKey])).toBe(row[secondKey] ?? undefined);
        }
      }),
    );
  });

  it("firstString preserves a string value", () => {
    fc.assert(
      fc.property(fc.string(), (text) => {
        expect(firstString({ label: text }, ["label"])).toBe(text);
        expect(firstString({ label: text }, ["missing"], "fallback")).toBe("fallback");
      }),
    );
  });

  it("firstNumber preserves a finite number value", () => {
    fc.assert(
      fc.property(finiteDouble, (number) => {
        expect(Object.is(firstNumber({ value: number }, ["value"]), number)).toBe(true);
      }),
    );
  });

  it("optStr and optNum preserve their successful value", () => {
    fc.assert(
      fc.property(fc.string(), finiteDouble, (text, number) => {
        expect(optStr(text)).toBe(text);
        expect(optNum(number)).toBe(number);
        expect(optStr(null)).toBeNull();
        expect(optNum(undefined)).toBeNull();
      }),
    );
  });

  it("asRecord returns the record itself and objectOr always returns a record", () => {
    fc.assert(
      fc.property(jsonValue, (value) => {
        if (isRecordValue(value)) expect(asRecord(value)).toBe(value);
        else expect(asRecord(value)).toBeNull();
        expect(isRecordValue(objectOr(value))).toBe(true);
      }),
    );
  });

  it("rows keeps every row object of an array", () => {
    fc.assert(
      fc.property(fc.array(jsonValue), (values) => {
        const expected = values.filter((value) => value !== null && typeof value === "object");
        expect(rows(values)).toEqual(expected);
      }),
    );
  });

  it("rows prefers an explicitly named envelope key when it is an array", () => {
    fc.assert(
      fc.property(
        fc.array(jsonValue),
        fc.dictionary(fc.string(), jsonValue),
        fc.constantFrom("goals", "links", "items", "custom"),
        (named, rest, key) => {
          const envelope = { ...rest, [key]: named };
          // A named key that IS an array wins even when empty - that is the
          // documented contract ("Get an array of rows from any common envelope").
          expect(rows(envelope, [key])).toEqual(
            named.filter((value) => value !== null && typeof value === "object"),
          );
        },
      ),
    );
  });

  it("count preserves a reported count and falls back to array length", () => {
    fc.assert(
      fc.property(finiteDouble, (number) => {
        expect(Object.is(count({ count: number }), number)).toBe(true);
        expect(Object.is(count({ total: number }), number)).toBe(true);
      }),
    );
    fc.assert(
      fc.property(fc.array(jsonValue), (values) => {
        expect(count(values)).toBe(values.length);
      }),
    );
  });

  it("measuredCount accepts exactly finite non-negative numbers", () => {
    fc.assert(
      fc.property(fc.nat(), (value) => {
        expect(measuredCount(value)).toBe(value);
      }),
    );
    fc.assert(
      fc.property(
        fc.constantFrom<unknown>(Number.NaN, Infinity, -Infinity, -1, "1", null, undefined, {}, []),
        (value) => {
          expect(measuredCount(value)).toBeNull();
        },
      ),
    );
  });

  it("optCounts is strict: a fully numeric table or null", () => {
    fc.assert(
      fc.property(countsRecord, (counts) => {
        expect(optCounts(counts)).toEqual(counts);
      }),
    );
    fc.assert(
      fc.property(countsRecord, fc.string(), jsonValue, (counts, key, bad) => {
        fc.pre(typeof bad !== "number");
        expect(optCounts({ ...counts, [key]: bad })).toBeNull();
      }),
    );
    expect(optCounts(null)).toBeNull();
    expect(optCounts([])).toBeNull();
  });

  it("countMap keeps only finite numeric entries", () => {
    fc.assert(
      fc.property(jsonDictionary, (value) => {
        const expected = Object.fromEntries(
          Object.entries(value).filter(
            ([, entry]) => typeof entry === "number" && Number.isFinite(entry),
          ),
        );
        expect(countMap(value)).toEqual(expected);
      }),
    );
  });

  it("entity unwraps a named entity and otherwise returns the record", () => {
    fc.assert(
      fc.property(jsonDictionary, fc.string(), (row, key) => {
        const value = row[key];
        const result = entity(row, [key]);
        if (value !== null && typeof value === "object") {
          expect(result).toBe(value);
        } else {
          expect(result).toBe(row);
        }
      }),
    );
  });
});
