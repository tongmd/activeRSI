const localized = [...document.querySelectorAll('[data-zh]')].map(element => [element, element.innerHTML]);
const languages = [...document.querySelectorAll('[data-lang]')];
const copy = document.querySelector('.copy');
const status = document.querySelector('#copy-status');
let lang = 'en';
let reset;

function setLanguage(language) {
  clearTimeout(reset);
  lang = language;
  document.documentElement.lang = language === 'zh' ? 'zh-CN' : 'en';
  document.title = language === 'zh' ? 'activeRSI — 个人 Agent 的持续学习插件' : 'activeRSI — Continual learning for personal agents';
  languages.forEach(button => button.setAttribute('aria-pressed', button.dataset.lang === language));
  for (const [element, english] of localized) {
    if (language === 'zh') element.textContent = element.dataset.zh;
    else element.innerHTML = english;
  }
  status.textContent = '';
  try { localStorage.setItem('activersi-lang',language); } catch {}
}
for (const button of languages) button.addEventListener('click', () => setLanguage(button.dataset.lang));
try { if (localStorage.getItem('activersi-lang') === 'zh') setLanguage('zh'); } catch {}

const tabs = [...document.querySelectorAll('[role=tab]')];
function selectTab(selected) {
  for (const tab of tabs) {
    const active = tab === selected;
    tab.setAttribute('aria-selected', active);
    tab.tabIndex = active ? 0 : -1;
    document.getElementById(tab.getAttribute('aria-controls')).hidden = !active;
  }
}
tabs.forEach((tab, index) => {
  tab.addEventListener('click', () => selectTab(tab));
  tab.addEventListener('keydown', event => {
    const target = {ArrowLeft:1-index,ArrowRight:1-index,Home:0,End:1}[event.key];
    if (target === undefined) return;
    event.preventDefault();
    selectTab(tabs[target]);
    tabs[target].focus();
  });
});
copy.addEventListener('click', async () => {
  const prompt = document.querySelector('#prompt pre');
  try {
    await navigator.clipboard.writeText(prompt.textContent);
    copy.textContent = status.textContent = lang === 'zh' ? '已复制 ✓' : 'Copied ✓';
  } catch {
    const range = document.createRange();
    range.selectNodeContents(prompt);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    copy.textContent = status.textContent = lang === 'zh' ? '已选中，请复制' : 'Selected; copy manually';
  }
  clearTimeout(reset);
  reset = setTimeout(() => { copy.textContent = lang === 'zh' ? '复制提示词' : 'Copy agent prompt'; }, 2400);
});
