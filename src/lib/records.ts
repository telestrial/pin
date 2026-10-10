// Reading a whole collection of the doc's records as parsed JSON.

import { getRecord, listRecords } from './docs'

/** Every record in `collection`, keyed by rkey and parsed. A record that will not read or
 *  parse is one fewer row, nothing more. */
export async function readAll<T>(collection: string): Promise<[string, T][]> {
  const out: [string, T][] = []
  for (const rkey of await listRecords(collection)) {
    const bytes = await getRecord(collection, rkey)
    if (!bytes) continue
    try {
      out.push([rkey, JSON.parse(new TextDecoder().decode(bytes)) as T])
    } catch {
      // A record that will not parse is one fewer row, nothing more.
    }
  }
  return out
}
