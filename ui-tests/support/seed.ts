// Where a text holds the hub's recovery seed (I4; §16, decision 121, "The
// Recovery Kit"), in any of the shapes a leak would take: whole or in
// groups, with any separator or none, in capital or small letters, or as
// the hex of its bytes. features/ui/recovery_kit.feature checks every place
// the seed must not reach with it; seed.test.ts tests it.

/** Whether `text` holds the seed `seed` (its 52 characters, no hyphen) or
 *  its bytes as `hex`: the whole seed once all but its letters and digits
 *  are dropped, two of its groups in a row with anything but a letter or a
 *  digit between them, or the hex, each in either case. */
export function holdsSeed(text: string, seed: string, hex: string): boolean {
  if (
    text
      .toUpperCase()
      .replace(/[^0-9A-Z]/g, "")
      .includes(seed.toUpperCase())
  )
    return true;
  if (text.toLowerCase().includes(hex.toLowerCase())) return true;
  const groups = seed.match(/.{4}/g) ?? [];
  for (let start = 0; start + 2 <= groups.length; start += 1) {
    const [first, second] = groups.slice(start, start + 2);
    if (new RegExp(`${first}[^0-9A-Za-z]*${second}`, "i").test(text)) return true;
  }
  return false;
}
