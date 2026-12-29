const COLOR_PREFIXES = [
  "bg",
  "text",
  "border",
  "ring",
  "ring-offset",
  "divide",
  "outline",
  "fill",
  "stroke",
  "from",
  "via",
  "to",
  "placeholder",
  "accent",
  "caret",
  "decoration",
  "shadow",
];
const COLOR_FAMILIES = [
  "slate",
  "gray",
  "zinc",
  "neutral",
  "stone",
  "red",
  "orange",
  "amber",
  "yellow",
  "lime",
  "green",
  "emerald",
  "teal",
  "cyan",
  "sky",
  "blue",
  "indigo",
  "violet",
  "purple",
  "fuchsia",
  "pink",
  "rose",
];

/** Find Tailwind palette classes that bypass the semantic color tokens. */
export function findRawTailwindColors(source) {
  const pattern = new RegExp(
    `\\b(?:${COLOR_PREFIXES.join("|")})-(?:${COLOR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
      `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
    "g",
  );
  return [...source.matchAll(pattern)].map((match) => match[0]);
}

/** Find literal hexadecimal colors in source text. */
export function findHexColorLiterals(source) {
  return [...source.matchAll(/#[0-9a-fA-F]{3,8}\b/g)].map((match) => match[0]);
}
