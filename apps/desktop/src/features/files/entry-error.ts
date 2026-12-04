/**
 * The engine stores an entry's last failure as "<step>: <reason>", for example
 * "verify: missing at destination". This turns the known reasons into a sentence a
 * person can act on. Any other text keeps its reason, without the step prefix.
 */
const KNOWN_REASONS: Record<string, string> = {
  "missing at destination": "The backup copy is missing from the backup drive.",
  "content hash mismatch": "The backup copy does not match the original.",
  "destination content hash mismatch": "The backup copy does not match the original.",
};

export function entryErrorText(raw: string): string {
  const reason = raw.replace(/^[a-z-]+:\s*/, "").trim();
  const known = KNOWN_REASONS[reason];
  if (known) return known;
  if (!reason) return raw;
  return reason.charAt(0).toUpperCase() + reason.slice(1);
}
