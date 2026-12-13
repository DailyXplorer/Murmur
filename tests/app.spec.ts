import { test, expect } from "@playwright/test";

const luminance = ([red, green, blue]: number[]): number => {
  const channels = [red, green, blue].map((channel) => {
    const value = channel / 255;
    return value <= 0.04045
      ? value / 12.92
      : Math.pow((value + 0.055) / 1.055, 2.4);
  });

  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
};

const contrastRatio = (first: number[], second: number[]): number => {
  const lighter = Math.max(luminance(first), luminance(second));
  const darker = Math.min(luminance(first), luminance(second));
  return (lighter + 0.05) / (darker + 0.05);
};

const largestChannelDifference = (first: number[], second: number[]): number =>
  Math.max(...first.map((channel, index) => Math.abs(channel - second[index])));

test.describe("Murmur App", () => {
  test("dev server responds", async ({ page }) => {
    const response = await page.goto("/");
    expect(response?.status()).toBe(200);
  });

  test("page has html structure", async ({ page }) => {
    await page.goto("/");

    const html = await page.content();
    expect(html).toContain("<html");
    expect(html).toContain("<body");
  });

  test("logo fill follows every accent color", async ({ page }) => {
    await page.goto("/");

    const samples = await page.evaluate(async () => {
      const accents = ["pink", "blue", "green", "yellow", "orange", "red"];
      const logo = new Image();
      logo.src = "/src/assets/murmur-text-logo.webp";
      await logo.decode();

      return accents.map((accent) => {
        document.documentElement.dataset.accentColor = accent;
        // The Astryx palette is picked by its own attribute (applyAccentColor).
        document.documentElement.setAttribute(
          "data-astryx-theme",
          accent === "pink" ? "murmur" : `murmur-${accent}`,
        );
        const styles = getComputedStyle(document.documentElement);
        const filter =
          styles.getPropertyValue("--accent-image-filter").trim() || "none";
        // The light accent fill, which the tinted logo matches.
        const probe = document.createElement("span");
        probe.style.colorScheme = "light";
        probe.style.color = "var(--color-accent)";
        document.body.append(probe);
        const expected = getComputedStyle(probe).color;
        probe.remove();
        const canvas = document.createElement("canvas");
        canvas.width = logo.naturalWidth;
        canvas.height = logo.naturalHeight;
        const context = canvas.getContext("2d");

        if (!context) throw new Error("Canvas 2D context is unavailable");

        context.filter = filter;
        context.drawImage(logo, 0, 0);
        const [red, green, blue] = context.getImageData(
          Math.round(logo.naturalWidth * 0.164),
          Math.round(logo.naturalHeight * 0.28),
          1,
          1,
        ).data;

        return { accent, actual: [red, green, blue], expected };
      });
    });

    for (const { accent, actual, expected } of samples) {
      const expectedChannels = expected
        .match(/\d+(\.\d+)?/g)
        ?.slice(0, 3)
        .map(Number);

      expect(
        expectedChannels,
        `${accent} exposes an accent color`,
      ).toBeTruthy();
      expect(
        Math.max(
          ...actual.map((channel, index) =>
            Math.abs(channel - (expectedChannels?.[index] ?? channel)),
          ),
        ),
        `${accent} logo fill matches its accent token`,
      ).toBeLessThanOrEqual(12);
    }
  });

  test("solid surfaces follow every accent color with readable text", async ({
    page,
  }) => {
    await page.goto("/");

    const samples = await page.evaluate(() => {
      const accents = ["pink", "blue", "green", "yellow", "orange", "red"];
      const themes = ["light", "dark"];
      const properties = [
        "--color-logo-primary",
        "--color-background-ui",
        "--color-background-ui-hover",
        "--color-background-ui-active",
        "--color-on-accent",
      ];
      const canvas = document.createElement("canvas");
      canvas.width = 1;
      canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      const probe = document.createElement("div");
      document.body.appendChild(probe);

      if (!context) throw new Error("Canvas 2D context is unavailable");

      const resolveColor = (property: string): number[] => {
        probe.style.backgroundColor = `var(${property})`;
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = "#000000";
        context.fillStyle = getComputedStyle(probe).backgroundColor;
        context.fillRect(0, 0, 1, 1);
        return Array.from(context.getImageData(0, 0, 1, 1).data.slice(0, 3));
      };

      const results = themes.flatMap((theme) => {
        document.documentElement.dataset.theme = theme;

        return accents.map((accent) => {
          document.documentElement.dataset.accentColor = accent;
          // The Astryx palette is picked by its own attribute (applyAccentColor).
          document.documentElement.setAttribute(
            "data-astryx-theme",
            accent === "pink" ? "murmur" : `murmur-${accent}`,
          );
          const colors = Object.fromEntries(
            properties.map((property) => [property, resolveColor(property)]),
          );

          return { accent, theme, colors };
        });
      });

      probe.remove();
      return results;
    });

    for (const { accent, theme, colors } of samples) {
      const logo = colors["--color-logo-primary"];
      const resting = colors["--color-background-ui"];
      const hover = colors["--color-background-ui-hover"];
      const active = colors["--color-background-ui-active"];
      const foreground = colors["--color-on-accent"];
      const label = `${accent} in ${theme} mode`;
      const hoverDifference = largestChannelDifference(resting, hover);
      const activeDifference = largestChannelDifference(resting, active);

      expect(resting, `${label} uses the active logo color`).toEqual(logo);
      for (const [state, background] of [
        ["resting", resting],
        ["hover", hover],
        ["pressed", active],
      ] as const) {
        expect(
          contrastRatio(background, foreground),
          `${label} keeps ${state} text contrast above 4.5:1`,
        ).toBeGreaterThanOrEqual(4.5);
      }
      expect(
        hoverDifference,
        `${label} has a visible hover state`,
      ).toBeGreaterThan(0);
      expect(
        activeDifference,
        `${label} has a stronger pressed state than hover`,
      ).toBeGreaterThan(hoverDifference);
      expect(
        activeDifference,
        `${label} keeps the pressed state close to the selected color`,
      ).toBeLessThanOrEqual(32);
      // No hex fallback for color-mix any more: Astryx itself needs a
      // WebKit recent enough to have it.
    }
  });

  test("checked toggle keeps a contrasting thumb for every accent", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/accent-controls.html");

    const samples = await page.evaluate(() => {
      // Astryx's switch: a track that takes the accent when on, and a thumb
      // in the colour drawn on the accent.
      const track = document.querySelector<HTMLElement>(
        ".astryx-switch[data-checked]",
      );
      const thumb = track?.querySelector<HTMLElement>(".astryx-switch-thumb");
      const accents = ["pink", "blue", "green", "yellow", "orange", "red"];
      const themes = ["light", "dark"];
      const canvas = document.createElement("canvas");
      canvas.width = 1;
      canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });

      if (!track || !thumb) throw new Error("Toggle track is unavailable");
      if (!context) throw new Error("Canvas 2D context is unavailable");

      const toRgb = (color: string): number[] => {
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = "#000000";
        context.fillStyle = color;
        context.fillRect(0, 0, 1, 1);
        return Array.from(context.getImageData(0, 0, 1, 1).data.slice(0, 3));
      };

      return themes.flatMap((theme) => {
        document.documentElement.dataset.theme = theme;

        return accents.map((accent) => {
          document.documentElement.dataset.accentColor = accent;
          // The Astryx palette is picked by its own attribute (applyAccentColor).
          document.documentElement.setAttribute(
            "data-astryx-theme",
            accent === "pink" ? "murmur" : `murmur-${accent}`,
          );

          return {
            accent,
            theme,
            track: toRgb(getComputedStyle(track).backgroundColor),
            thumb: toRgb(getComputedStyle(thumb).backgroundColor),
          };
        });
      });
    });

    for (const { accent, theme, track, thumb } of samples) {
      expect(
        contrastRatio(track, thumb),
        `${accent} in ${theme} mode keeps the thumb above 3:1 on its track`,
      ).toBeGreaterThanOrEqual(3);
    }
  });

  test("primary button shows a contrasting focus ring for every accent", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/accent-controls.html");
    // Keyboard focus, so :focus-visible applies.
    const donate = page.getByRole("button", { name: "Donate" });
    for (let tab = 0; tab < 10; tab++) {
      await page.keyboard.press("Tab");
      if (await donate.evaluate((button) => button.matches(":focus"))) break;
    }

    const samples = await page.evaluate(() => {
      const button = Array.from(document.querySelectorAll("button")).find(
        (candidate) => candidate.textContent === "Donate",
      );
      const accents = ["pink", "blue", "green", "yellow", "orange", "red"];
      const themes = ["light", "dark"];
      const canvas = document.createElement("canvas");
      canvas.width = 1;
      canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });

      if (!button) throw new Error("Primary button is unavailable");
      if (!context) throw new Error("Canvas 2D context is unavailable");

      const toRgb = (color: string): number[] => {
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = "#000000";
        context.fillStyle = color;
        context.fillRect(0, 0, 1, 1);
        return Array.from(context.getImageData(0, 0, 1, 1).data.slice(0, 3));
      };

      return themes.flatMap((theme) => {
        document.documentElement.dataset.theme = theme;

        return accents.map((accent) => {
          document.documentElement.dataset.accentColor = accent;
          // The Astryx palette is picked by its own attribute (applyAccentColor).
          document.documentElement.setAttribute(
            "data-astryx-theme",
            accent === "pink" ? "murmur" : `murmur-${accent}`,
          );
          const style = getComputedStyle(button);

          return {
            accent,
            theme,
            focusVisible: button.matches(":focus-visible"),
            outline: `${style.outlineStyle} ${style.outlineWidth}`,
            ring: toRgb(style.outlineColor),
            page: toRgb(getComputedStyle(document.body).backgroundColor),
          };
        });
      });
    });

    for (const {
      accent,
      theme,
      focusVisible,
      outline,
      ring,
      page: under,
    } of samples) {
      const label = `${accent} in ${theme} mode`;
      expect(focusVisible, `${label} is keyboard focused`).toBe(true);
      // Astryx draws focus as an outline, never as a box-shadow.
      expect(outline, `${label} draws a focus outline`).not.toMatch(/^none/);
      expect(
        contrastRatio(under, ring),
        `${label} keeps focus contrast above 3:1`,
      ).toBeGreaterThanOrEqual(3);
    }
  });

  test("range fills stay distinct from their unfilled tracks", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/accent-controls.html");

    const samples = await page.evaluate(() => {
      const ranges = Array.from(
        document.querySelectorAll<HTMLInputElement>('input[type="range"]'),
      );
      const accents = ["pink", "blue", "green", "yellow", "orange", "red"];
      const themes = ["light", "dark"];
      const canvas = document.createElement("canvas");
      canvas.width = 1;
      canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      const probe = document.createElement("div");
      document.body.appendChild(probe);

      // The audio player's seek bar is the one native range left; the
      // Slider is Astryx's own and draws its fill itself.
      if (ranges.length !== 1)
        throw new Error("Range fixtures are unavailable");
      if (!context) throw new Error("Canvas 2D context is unavailable");

      const resolveColor = (property: string): number[] => {
        probe.style.backgroundColor = `var(${property})`;
        context.clearRect(0, 0, 1, 1);
        context.fillStyle = "#000000";
        context.fillStyle = getComputedStyle(probe).backgroundColor;
        context.fillRect(0, 0, 1, 1);
        return Array.from(context.getImageData(0, 0, 1, 1).data.slice(0, 3));
      };

      const results = themes.flatMap((theme) => {
        document.documentElement.dataset.theme = theme;

        return accents.map((accent) => {
          document.documentElement.dataset.accentColor = accent;
          // The Astryx palette is picked by its own attribute (applyAccentColor).
          document.documentElement.setAttribute(
            "data-astryx-theme",
            accent === "pink" ? "murmur" : `murmur-${accent}`,
          );

          return {
            accent,
            theme,
            fill: resolveColor("--color-background-ui"),
            track: resolveColor("--color-slider-track"),
            backgrounds: ranges.map(
              (range) => getComputedStyle(range).backgroundImage,
            ),
          };
        });
      });

      probe.remove();
      return results;
    });

    for (const { accent, theme, fill, track, backgrounds } of samples) {
      const label = `${accent} in ${theme} mode`;
      const fillColor = `rgb(${fill.join(", ")})`;
      const trackColor = `rgb(${track.join(", ")})`;

      expect(
        contrastRatio(fill, track),
        `${label} keeps filled and unfilled ranges above 3:1`,
      ).toBeGreaterThanOrEqual(3);
      for (const background of backgrounds) {
        expect(background, `${label} range uses the selected fill`).toContain(
          fillColor,
        );
        expect(background, `${label} range uses the neutral track`).toContain(
          trackColor,
        );
      }
    }
  });
});
