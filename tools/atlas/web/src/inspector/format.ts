import type { Ev, Format, Src } from '../types'

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/**
 * The probe's request URL re-based onto another environment: the probe base prefix of `url` swapped for `toBase`.
 * A `{{…}}` placeholder in the probe base matches whatever the probe filled in; `toBase` is kept verbatim, templates
 * and all. null when `url` doesn't start with the probe base.
 */
export function swapBase(url: string, probeBase: string, toBase: string): string | null {
  const pattern = probeBase.split(/\{\{[^}]*\}\}/).map(escape).join('[^/]*?')
  const m = new RegExp(`^${pattern}`).exec(url)
  return m ? toBase + url.slice(m[0].length) : null
}

const decode = (s: string) => {
  try {
    return decodeURIComponent(s.replace(/\+/g, ' '))
  } catch {
    return s
  }
}

/**
 * The shown URL's badge (M1). The probe ran with the development config, so its URL is verbatim in development
 * ("ran"); re-based onto another environment's config it is "declared"; unmatched, it is the probe's own ("ran").
 */
export function urlEv(rebased: boolean, env: string): Ev {
  return rebased && env !== 'development' ? 'declared' : 'ran'
}

/** An x-www-form-urlencoded body as decoded `key = value` lines. */
export function formLines(body: string): string[] {
  return body.split('&').filter(Boolean).map(pair => {
    const i = pair.indexOf('=')
    return i < 0 ? decode(pair) : `${decode(pair.slice(0, i))} = ${decode(pair.slice(i + 1))}`
  })
}

/** A request body for reading: pretty JSON, decoded form lines, anything else (or unparseable JSON) raw. */
export function prettyBody(body: string, format: Format | null): string {
  if (format === 'form') return formLines(body).join('\n')
  try {
    if (format === 'json' || /^\s*[[{]/.test(body)) return JSON.stringify(JSON.parse(body), null, 2)
  } catch { /* not JSON after all: show it raw */ }
  return body
}

/**
 * Which sample the Request tab shows: the pm picked in the drawer, else the selected pm, even when that pm has no
 * sample (the tab then says so). Never another pm's sample. Non-pm stations have one sample, "default".
 */
export function sampleKey(pmAware: boolean, pick: string | undefined, pm: string): string {
  return pmAware ? (pick ?? pm) : 'default'
}

/** A source line as a GitHub permalink at the build commit, and a vscode:// link into the local checkout. */
export function codeLinks(src: Src, repoUrl: string, commit: string, repoDir: string) {
  return {
    github: `${repoUrl}/blob/${commit}/${src.file}#L${src.line}`,
    vscode: `vscode://file${repoDir}/${src.file}:${src.line}`,
  }
}
