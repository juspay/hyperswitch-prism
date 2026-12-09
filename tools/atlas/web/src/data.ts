import type { Atlas, Detail } from './types'

// Relative URLs: the built app is served from any static path (vite base './').
async function getJson<T>(url: string): Promise<T> {
  const res = await fetch(url)
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`)
  try {
    return (await res.json()) as T
  } catch {
    throw new Error(`${url} is not JSON`)
  }
}

export async function loadAtlas(): Promise<Atlas> {
  const atlas = await getJson<Atlas>('data/atlas.json')
  if (atlas.schema !== 1) throw new Error(`data/atlas.json is schema ${atlas.schema}; this page reads schema 1`)
  return atlas
}

const details = new Map<string, Promise<Detail>>()

/** A connector's probe samples and files, fetched once per id; a failed fetch is retried on the next call. */
export function loadDetail(id: string): Promise<Detail> {
  let detail = details.get(id)
  if (!detail) {
    detail = getJson<Detail>(`data/connectors/${encodeURIComponent(id)}.json`)
    detail.catch(() => details.delete(id))
    details.set(id, detail)
  }
  return detail
}
