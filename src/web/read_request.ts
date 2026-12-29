// Web only: whether a dictated question ends by asking for the answer to be read aloud.

const ENDING = "(?:줘|줘요|줘라|주세요|줄래|줄래요|주라)";
// "말로 …줘": such a word, then up to 12 characters before the ending.
const BY_VOICE = new RegExp(
  `(?:^|\\s)(?:말로|말로도|소리로|소리 ?내서|소리 ?내어|음성으로|목소리로).{0,12}${ENDING}$`,
  "u",
);
// "읽어 줘", "들려줘".
const READ_IT = new RegExp(`(?:읽어|들려)\\s?${ENDING}$`, "u");

export function endsWithReadRequest(text: string): boolean {
  const trimmed = text.replace(/[\s.?!~…,]+$/u, "");
  return BY_VOICE.test(trimmed) || READ_IT.test(trimmed);
}
