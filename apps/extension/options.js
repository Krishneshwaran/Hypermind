import { api, getConfig } from './api.js'

const $ = id => document.getElementById(id)
const status = t => { $('status').textContent = t }

async function originPermission(base) {
  const origin = new URL(base).origin + '/*'
  return chrome.permissions.request({ origins: [origin] })
}

async function showSigned() {
  const cfg = await getConfig()
  const me = await api('/v1/me', { team: false })
  const sel = $('team')
  sel.innerHTML = ''
  for (const t of me.teams) {
    const o = document.createElement('option')
    o.value = t.id
    o.textContent = t.kind === 'personal' ? 'My mind (private)' : t.name
    sel.appendChild(o)
  }
  sel.value = cfg.teamId || me.teams[0]?.id || ''
  const pickTeam = () => chrome.storage.local.set({ teamId: sel.value, teamName: sel.selectedOptions[0]?.textContent || '' })
  sel.onchange = pickTeam
  await pickTeam()
  $('login').hidden = true
  $('signed').hidden = false
}

async function main() {
  const cfg = await getConfig()
  $('apiBase').value = cfg.apiBase
  if (cfg.token) {
    try { await showSigned() } catch (e) { status(e.message) }
  }
  $('login').onsubmit = async e => {
    e.preventDefault()
    const base = $('apiBase').value.trim().replace(/\/+$/, '')
    try {
      if (!(await originPermission(base))) return status('Permission to reach that address was not given.')
      const res = await fetch(base + '/v1/auth/login', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email: $('email').value.trim(), password: $('password').value }),
      })
      if (!res.ok) return status(res.status === 401 ? 'Wrong email or password.' : `Sign-in failed (${res.status}).`)
      const { token } = await res.json()
      $('password').value = ''
      await chrome.storage.local.set({ apiBase: base, token })
      await showSigned()
      status('')
    } catch (err) {
      status(`Could not reach ${base}: ${err.message}`)
    }
  }
  $('logout').onclick = async () => {
    try { await api('/v1/auth/logout', { method: 'POST', team: false }) } catch { /* already invalid */ }
    await chrome.storage.local.remove(['token', 'teamId', 'teamName'])
    $('signed').hidden = true
    $('login').hidden = false
  }
}

main()
