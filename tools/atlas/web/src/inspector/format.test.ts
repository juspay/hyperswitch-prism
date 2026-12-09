import { describe, expect, it } from 'vitest'
import { codeLinks, formLines, prettyBody, sampleKey, swapBase, urlEv } from './format'

describe('sampleKey', () => {
  it('keeps the selected pm even when it has no sample, never falling back to another pm', () => {
    expect(sampleKey(true, undefined, 'Card')).toBe('Card')
  })
  it('prefers the pm picked in the drawer; non-pm stations read "default"', () => {
    expect(sampleKey(true, 'Ideal', 'Card')).toBe('Ideal')
    expect(sampleKey(false, 'Ideal', 'Card')).toBe('default')
  })
})

describe('swapBase', () => {
  it('swaps the probe base prefix for the env base', () => {
    expect(swapBase('https://api.stripe.com/v1/payment_intents', 'https://api.stripe.com/', 'https://sandbox.example/'))
      .toBe('https://sandbox.example/v1/payment_intents')
  })
  it('matches a templated probe base the probe filled in, and keeps the target template verbatim', () => {
    expect(swapBase('https://api.sandbox.checkout.com/payments', 'https://{{optional_client_id}}api.sandbox.checkout.com',
      'https://{{optional_client_id}}api.checkout.com')).toBe('https://{{optional_client_id}}api.checkout.com/payments')
  })
  it('returns null when the probe base is not a prefix', () => {
    expect(swapBase('https://other.example/x', 'https://api.stripe.com/', 'https://sandbox.example/')).toBeNull()
  })
})

describe('formLines', () => {
  it('decodes a form body into key = value lines', () => {
    expect(formLines('a=1&b%5Bc%5D=x%20y')).toEqual(['a = 1', 'b[c] = x y'])
  })
  it('reads + as space, keeps = in values, and survives bad escapes', () => {
    expect(formLines('q=a+b&t=x=y&bad=%E0%A4%A')).toEqual(['q = a b', 't = x=y', 'bad = %E0%A4%A'])
  })
})

describe('prettyBody', () => {
  it('pretty-prints JSON, decodes forms, passes anything else through', () => {
    expect(prettyBody('{"a":1}', 'json')).toBe('{\n  "a": 1\n}')
    expect(prettyBody('a=1&b=2', 'form')).toBe('a = 1\nb = 2')
    expect(prettyBody('<x/>', 'xml')).toBe('<x/>')
    expect(prettyBody('{bad', 'json')).toBe('{bad')
  })
})

describe('codeLinks', () => {
  it('builds a GitHub permalink at the build commit and a vscode link into the local repo', () => {
    expect(codeLinks({ file: 'a/b.rs', line: 7 }, 'https://github.com/juspay/hyperswitch-prism', 'abc', '/repo')).toEqual({
      github: 'https://github.com/juspay/hyperswitch-prism/blob/abc/a/b.rs#L7',
      vscode: 'vscode://file/repo/a/b.rs:7',
    })
  })
})

describe('urlEv', () => {
  it('badges the development URL ran: the probe sent it verbatim (M1)', () => {
    expect(urlEv(true, 'development')).toBe('ran')
    expect(urlEv(true, 'sandbox')).toBe('declared')
    expect(urlEv(false, 'production')).toBe('ran')
  })
})
