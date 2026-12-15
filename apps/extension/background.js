// Service worker: context menus (page, link, selection, image) and the keyboard shortcut.
import { isSavable, save, saveImage } from './api.js'

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({ id: 'hm-page', title: 'Save page to HyperMind', contexts: ['page'] })
  chrome.contextMenus.create({ id: 'hm-link', title: 'Save link to HyperMind', contexts: ['link'] })
  chrome.contextMenus.create({ id: 'hm-selection', title: 'Save selection to HyperMind', contexts: ['selection'] })
  chrome.contextMenus.create({ id: 'hm-image', title: 'Save image to HyperMind', contexts: ['image'] })
})

function badge(text, color) {
  chrome.action.setBadgeBackgroundColor({ color })
  chrome.action.setBadgeText({ text })
  setTimeout(() => chrome.action.setBadgeText({ text: '' }), 2500)
}

async function run(fn) {
  try {
    const r = await fn()
    badge(r.status === 'duplicate' ? '=' : '✓', r.status === 'duplicate' ? '#6b6b6b' : '#16a34a')
  } catch (e) {
    console.warn('HyperMind:', e.message)
    badge('!', '#e82646')
  }
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  if (info.menuItemId === 'hm-page' && isSavable(tab?.url)) run(() => save({ url: tab.url }))
  if (info.menuItemId === 'hm-link' && isSavable(info.linkUrl)) run(() => save({ url: info.linkUrl }))
  if (info.menuItemId === 'hm-selection' && info.selectionText)
    run(() => save({ text: info.selectionText, note: tab?.url ? `From ${tab.title || tab.url} (${tab.url})` : undefined }))
  if (info.menuItemId === 'hm-image' && info.srcUrl)
    run(() => saveImage(info.srcUrl, tab?.url ? `Image from ${tab.title || tab.url} (${tab.url})` : undefined))
})

chrome.commands.onCommand.addListener(async cmd => {
  if (cmd !== 'save-page') return
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true })
  if (isSavable(tab?.url)) run(() => save({ url: tab.url }))
})
