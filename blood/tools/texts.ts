import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import type { Random } from "./random";

export const FIELD = "\u001f";
export const ITEM = "\u001e";

const SOURCES = [
  "audio_toolkit/text.rs",
  "audio_toolkit/text",
  "audio_toolkit/text_passes",
  "engine/local/seams.rs",
  "engine/local/unknown.rs",
  "engine/local/holes.rs",
];

function rustFiles(path: string): string[] {
  if (statSync(path).isFile()) return [path];
  return readdirSync(path)
    .sort()
    .flatMap((name) => rustFiles(join(path, name)))
    .filter((file) => file.endsWith(".rs"));
}

function unescape(literal: string): string {
  return literal.replace(
    /\\(?:u\{([0-9a-fA-F]+)\}|(\r?\n\s*)|(.))/g,
    (_, code?: string, continued?: string, char?: string) => {
      if (code) return String.fromCodePoint(parseInt(code, 16));
      if (continued) return "";
      return { n: "\n", r: "\r", t: "\t", "0": "\0" }[char!] ?? char!;
    },
  );
}

/**
 * Every string the shipped Rust and its tests write for these modules: the
 * inputs and the expected texts of each test, and the words the passes look
 * for. A test added on the Rust side reaches the port through here.
 */
export function rustLiterals(srcTauri: string): string[] {
  const literals = new Set<string>();
  for (const source of SOURCES) {
    for (const file of rustFiles(join(srcTauri, "src", source))) {
      const code = readFileSync(file, "utf8")
        .replace(/^\s*\/\/.*$/gm, "")
        .replace(/'"'/g, "");
      for (const [, literal] of code.matchAll(/"((?:[^"\\]|\\[^])*)"/g)) {
        const text = unescape(literal);
        if (!text.includes(FIELD) && !text.includes(ITEM)) literals.add(text);
      }
    }
  }
  return [...literals];
}

/** Characters whose handling is easy to get wrong in a port. */
const ODD = [
  " ",
  "  ",
  "\u00a0",
  "\u202f",
  "\u2009",
  "\u3000",
  "\u0085",
  "\t",
  "\n",
  "\r\n",
  "\n\n",
  "é",
  "e\u0301",
  "ﬁ",
  "ß",
  "ẞ",
  "İ",
  "ı",
  "Σ",
  "ΑΣ",
  "ς",
  "ǅ",
  "Å",
  "Å",
  "œ",
  "Œ",
  "Æ",
  "中文",
  "かな",
  "한국어",
  "עברית",
  "ا",
  "👩‍💻",
  "🇫🇷",
  "\u200b",
  "\ufeff",
  "½",
  "²",
  "Ⅷ",
  "٣",
  "'",
  "’",
  "‘",
  "“",
  "”",
  "«",
  "»",
  '"',
  "`",
  "```",
  "~~~",
  "\n```\n",
  "\n   ```\n",
  "\n    ```\n",
  "\n~~~\n",
  "\n   ~~~\n",
  "\n    ~~~\n",
  "-",
  "–",
  "—",
  "…",
  "...",
  ".",
  ",",
  ";",
  ":",
  "!",
  "?",
  "?!",
  "(",
  ")",
  "[",
  "]",
  "{",
  "}",
  "*",
  "**",
  "_",
  "#",
  "@",
  "&",
  "&amp;",
  "&#39;",
  "&#x27;",
  "%",
  "€",
  "$",
  "/",
  "\\",
  "<",
  ">",
  "<unk>",
  "http://",
  "https://a.b/c?d=e",
  "https://a.b/(c)",
  "https://a.b/[c]",
  "https://a.b/{c}",
  "[https://a.b/c]",
  "{https://a.b/c}",
  "'https://a.b/c'",
  "www.murmur.app",
  "www.murmur",
  "www.murmur?",
  "mailto:a@b.co",
  "a.b@c.fr",
  "qui?@c.fr",
  "a!b@c.fr",
  "non! a@c.fr",
  "~/x",
  "./x",
  "../x",
  "C:\\x",
  "src/main.rs:42",
  "src/a[b?]",
  "src/a{b?}",
  "(src/a?)",
  "14:30",
  "3,5",
  "16:9",
  ":)",
  ";-)",
];

/** A text made of words the passes know, odd characters and cut literals. */
export function fuzzText(
  random: Random,
  words: string[],
  literals: string[],
): string {
  let text = "";
  for (let left = random.int(1, 14); left > 0; left--) {
    const roll = random.next();
    if (roll < 0.62) {
      text += cased(random, random.pick(words));
    } else if (roll < 0.84) {
      text += random.pick(ODD);
    } else {
      const letters = [...random.pick(literals)];
      const start = random.int(0, letters.length + 1);
      text += letters
        .slice(start, start + random.int(0, Math.min(60, letters.length) + 1))
        .join("");
    }
    if (random.chance(0.8))
      text += random.chance(0.93) ? " " : random.pick(ODD);
  }
  return text;
}

/** `text` in a code fence, which not every closing line closes. */
export function fenced(random: Random, text: string): string {
  const fence = random.pick(["```", "~~~", "````"]);
  const indent = () => " ".repeat(random.int(0, 5));
  const before = random.pick(["", "Voilà :\n", "Quoi ?\n\n"]);
  const closing = random.pick([
    fence,
    fence,
    fence.slice(1),
    fence + "~",
    fence + " x",
  ]);
  return `${before}${indent()}${fence}\nquoi ?\n\n${text}\n${indent()}${closing}\nquoi ?`;
}

function cased(random: Random, word: string): string {
  const roll = random.next();
  if (roll < 0.75) return word;
  if (roll < 0.93) return word.slice(0, 1).toUpperCase() + word.slice(1);
  return word.toUpperCase();
}

/** `text` with a letter changed, dropped, doubled or two swapped. */
export function misheard(random: Random, text: string): string {
  const letters = [...text];
  for (let edits = random.int(0, 3); edits > 0 && letters.length > 1; edits--) {
    const at = random.int(0, letters.length);
    const roll = random.next();
    if (roll < 0.3) letters.splice(at, 1);
    else if (roll < 0.5) letters.splice(at, 0, letters[at]);
    else if (roll < 0.6)
      letters.splice(at, 0, random.pick([" ", "-", ".", "'"]));
    else if (roll < 0.8)
      letters[at] = random.pick([..."aeiouybcdfklmnprstéèç"]);
    else {
      const other = Math.min(at + 1, letters.length - 1);
      [letters[at], letters[other]] = [letters[other], letters[at]];
    }
  }
  return cased(random, letters.join(""));
}

/** What people put in Settings → Custom words, one of a kind each. */
export const CUSTOM_WORDS = [
  "Murmur",
  "ChatGPT",
  "Kubernetes",
  "PostgreSQL",
  "Claude Code",
  "TypeScript",
  "Tauri",
  "Parakeet",
  "Core Audio",
  "WebSocket",
  "Vercel",
  "GitHub Actions",
  "Clément Lefèvre",
  "Aïcha",
  "Nguyễn",
  "Château-Thierry",
  "Zoë",
  "Siobhán",
  "O'Connor",
  "L'Oréal",
  "iOS",
  "macOS",
  "SQLite",
  "OAuth",
  "K8s",
  "Next.js",
  "C++",
  "R&D",
  "Llama 3",
  "Straße",
];

const FIRST_NAMES = [
  "Amélie",
  "Baptiste",
  "Camille",
  "Dorothée",
  "Étienne",
  "Fatoumata",
  "Guillaume",
  "Héloïse",
  "Ignacio",
  "Joséphine",
  "Kateryna",
  "Léopold",
  "Mireille",
  "Noémie",
  "Octavio",
  "Philippe",
  "Quentin",
];
const LAST_NAMES = [
  "Abernathy",
  "Bogdanov",
  "Castellane",
  "Dumoulin",
  "Eriksson",
  "Fitzgerald",
  "Grandjean",
  "Hernandez",
  "Ibrahimi",
  "Jankowski",
];

/** As many custom words as the settings take (`MAX_CUSTOM_WORDS`). */
export const FULL_DICTIONARY = [
  ...CUSTOM_WORDS,
  ...FIRST_NAMES.flatMap((first) =>
    LAST_NAMES.map((last) => `${first} ${last}`),
  ),
].slice(0, 200);

/**
 * Custom words that reach rarely used rules, and what is said for each: a tie
 * between overlapping spans, a "&" beside a script the matcher leaves alone.
 */
export const CORNER_WORDS: [string, string[]][] = [
  ["Bora Bora", ["bora bora bora", "Bora bora"]],
  ["Lee中&Co", ["lee and co", "lee & co", "Lee and Co"]],
];

/** Sentences as people dictate them, commands and hesitations included. */
const SENTENCES = {
  en: [
    "um so I think we should move the meeting to Thursday afternoon because the design review is not done yet",
    "please send the invoice to the accounting team comma then archive the thread period",
    "the build failed again on the windows runner and I am not sure why uh maybe the cache is stale",
    "new line first we ship the update comma then we write the release notes full stop",
    "can you check whether the web socket stays open when the laptop goes to sleep question mark",
    "I talked to Siobhan about the Kubernetis cluster and she said the post grey SQL migration is ready",
    "open quote we never ship on a Friday close quote is what she told me",
    "my handle is at sign murmur app and the branch is feature underscore audio underscore tail",
    "the new line of products looks great but the comma in the title has to go",
    "it takes about two hundred milliseconds after the key is released which is what people notice",
  ],
  fr: [
    "euh donc je pense qu'on devrait déplacer la réunion à jeudi après-midi parce que la revue de design n'est pas finie",
    "envoie la facture à la comptabilité virgule puis archive la conversation point",
    "le build a encore échoué sur la machine windows et je ne sais pas pourquoi euh peut-être que le cache est périmé",
    "à la ligne d'abord on livre la mise à jour virgule ensuite on écrit les notes de version point",
    "est-ce que tu peux vérifier si la connexion reste ouverte quand l'ordinateur se met en veille ?",
    "j'ai parlé à Aicha du cluster Kubernetis et elle m'a dit que la migration post gré SQL est prête : enfin presque !",
    "ouvrez les guillemets on ne livre jamais un vendredi fermez les guillemets c'est ce qu'elle m'a dit",
    "mon adresse c'est clement arobase murmur point app et la branche c'est feature tiret bas audio",
    "la nouvelle ligne de produits est superbe mais la virgule dans le titre doit partir",
    "ça prend environ deux cents millisecondes après le relâchement de la touche ; c'est ce que les gens remarquent",
  ],
};

export type Voice = keyof typeof SENTENCES;

/** A dictation of about `words` words. */
export function dictation(random: Random, voice: Voice, words: number): string {
  const sentences: string[] = [];
  for (let count = 0; count < words;) {
    const sentence = random.pick(SENTENCES[voice]);
    sentences.push(sentence);
    count += sentence.split(" ").length;
  }
  return sentences
    .join(random.chance(0.5) ? ". " : " ")
    .split(" ")
    .slice(0, words)
    .join(" ");
}
