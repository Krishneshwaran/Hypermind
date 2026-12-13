import { getConfig, isSavable, save } from './api.js'

const $ = id => document.getElementById(id)
const tags = raw => [...new Set(raw.split(/[,\s]+/).map(t => t.replace(/^#/, '').trim()).filter(Boolean))].slice(0, 20)

async function selectedText(tabId) {
  try {
    const [r] = await chrome.scripting.executeScript({ target: { tabId }, func: () => String(getSelection() || '') })
    return (r?.result || '').trim()
  } catch {
    return '' // chrome:// pages and the web store cannot be scripted
  }
}

async function main() {
  const cfg = await getConfig()
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true })
  $('space').textContent = cfg.teamName ? `into ${cfg.teamName}` : ''
  $('title').textContent = tab?.title || tab?.url || ''
  $('options').onclick = e => { e.preventDefault(); chrome.runtime.openOptionsPage() }
  $('open').onclick = e => { e.preventDefault(); chrome.tabs.create({ url: cfg.apiBase.replace(':8080', ':3000') }) }
  if (!cfg.token) {
    $('status').textContent = 'Open Options to sign in first.'
    $('save').disabled = true
    return
  }
  const sel = tab?.id ? await selectedText(tab.id) : ''
  $('selection').parentElement.hidden = !sel
  $('selection').checked = false
  $('selection').onchange = () => { $('save').textContent = $('selection').checked ? 'Save selection' : 'Save page' }
  if (!isSavable(tab?.url) && !sel) {
    $('save').disabled = true
    $('status').textContent = 'This page cannot be saved.'
  }
  $('save').onclick = async () => {
    $('save').disabled = true
    $('status').textContent = 'Saving…'
    try {
      const note = $('note').value.trim()
      const r = $('selection').checked
        ? await save({ text: sel, note: note || `From ${tab.title || tab.url} (${tab.url})`, tags: tags($('tags').value) })
        : await save({ url: tab.url, note, tags: tags($('tags').value) })
      $('status').textContent = r.status === 'duplicate' ? 'Already saved in this space.' : 'Saved. HyperMind is reading it now.'
    } catch (e) {
      $('status').textContent = e.message
      $('save').disabled = false
    }
  }
}

main()
