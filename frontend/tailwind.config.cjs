/** @type {import('tailwindcss').Config} */
module.exports = {
  darkMode: ["class"],
  content: [
    "./src/pages/**/*.{js,ts,jsx,tsx,mdx}",
    "./src/components/**/*.{js,ts,jsx,tsx,mdx}",
    "./src/styles/**/*.{js,ts,jsx,tsx,mdx}",
    // Class strings are assembled in src/lib too (ui-catalog.ts,
    // status-vocabulary.ts, tone maps, ...). Tailwind v4 runs with
    // source(none), so a directory missing here silently loses its styles.
    "./src/lib/**/*.{js,ts,jsx,tsx,mdx}",
  ],
  theme: {
    extend: {
      colors: {
        border: "hsl(var(--border))",
        input: "hsl(var(--input))",
        ring: "hsl(var(--ring))",
        background: "hsl(var(--background))",
        foreground: "hsl(var(--foreground))",
        primary: {
          DEFAULT: "hsl(var(--primary))",
          foreground: "hsl(var(--primary-foreground))",
        },
        secondary: {
          DEFAULT: "hsl(var(--secondary))",
          foreground: "hsl(var(--secondary-foreground))",
        },
        muted: {
          DEFAULT: "hsl(var(--muted))",
          foreground: "hsl(var(--muted-foreground))",
        },
        accent: {
          DEFAULT: "hsl(var(--accent))",
          foreground: "hsl(var(--accent-foreground))",
        },
        card: {
          DEFAULT: "hsl(var(--card))",
          foreground: "hsl(var(--card-foreground))",
        },
        destructive: {
          DEFAULT: "hsl(var(--destructive))",
          foreground: "hsl(var(--destructive-foreground))",
        },
        popover: {
          DEFAULT: "hsl(var(--popover))",
          foreground: "hsl(var(--popover-foreground))",
        },
        agent: {
          surface: {
            canvas: "hsl(var(--agent-surface-canvas))",
            panel: "hsl(var(--agent-surface-panel))",
            card: "hsl(var(--agent-surface-card))",
            raised: "hsl(var(--agent-surface-raised))",
            overlay: "hsl(var(--agent-surface-overlay))",
          },
          ink: {
            primary: "hsl(var(--agent-ink-primary))",
            secondary: "hsl(var(--agent-ink-secondary))",
            tertiary: "hsl(var(--agent-ink-tertiary))",
            disabled: "hsl(var(--agent-ink-disabled))",
          },
          line: {
            subtle: "hsl(var(--agent-line-subtle))",
            default: "hsl(var(--agent-line-default))",
            strong: "hsl(var(--agent-line-strong))",
            focus: "hsl(var(--agent-line-focus))",
          },
          status: {
            online: "hsl(var(--agent-status-online))",
            busy: "hsl(var(--agent-status-busy))",
            attention: "hsl(var(--agent-status-attention))",
            error: "hsl(var(--agent-status-error))",
            offline: "hsl(var(--agent-status-offline))",
            paused: "hsl(var(--agent-status-paused))",
          },
          accent: {
            1: "hsl(var(--agent-accent-1))",
            2: "hsl(var(--agent-accent-2))",
            3: "hsl(var(--agent-accent-3))",
            4: "hsl(var(--agent-accent-4))",
            5: "hsl(var(--agent-accent-5))",
            6: "hsl(var(--agent-accent-6))",
            7: "hsl(var(--agent-accent-7))",
            8: "hsl(var(--agent-accent-8))",
          },
        },
      },
      borderRadius: {
        lg: "var(--radius)",
        md: "calc(var(--radius) - 2px)",
        sm: "calc(var(--radius) - 4px)",
      },
      // The elevation ladder is a Tailwind `boxShadow` entry rather than three
      // classes hand-written in `@layer components`, for one concrete reason:
      // only utilities get variants. As plain component classes, `hover:elev-2`
      // on a card and `max-md:elev-3` on the mobile sidebar drawer were
      // generated as dead classes that silently did nothing - the card never
      // lifted, and the drawer kept its shadow after it became full-screen.
      //
      // The values stay in `globals.css` as `--shadow-e1..3` so the geometry
      // remains themeable; `var()` here means a theme change re-tints all three
      // without touching this file.
      boxShadow: {
        elev: {
          1: "var(--shadow-e1)",
          2: "var(--shadow-e2)",
          3: "var(--shadow-e3)",
        },
      },
      // Motion, for the same reason as elevation: the scale is only real once it
      // is reachable from a class name. `transition-colors dur-fast` means
      // "hover feedback", which is a decision someone can read and review, where
      // `duration-150` is a number that happens to be near the right value.
      //
      // The `duration-*` values that shipped alongside this all mapped to
      // dur-fast, because every one of them was hover, press or entrance
      // feedback on a control the user had just acted on. dur-slow has no
      // consumer yet: nothing in the app currently animates a large move, and
      // adding a fifth duration to fill the gap would mean inventing the need.
      transitionDuration: {
        instant: "var(--dur-instant)",
        fast: "var(--dur-fast)",
        slow: "var(--dur-slow)",
      },
      transitionTimingFunction: {
        standard: "var(--ease-standard)",
        emphasised: "var(--ease-emphasised)",
      },
    },
  },
  plugins: [require("tailwindcss-animate")],
};
