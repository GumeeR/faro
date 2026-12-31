// Nombres que son palabras reservadas solo en algunos sitios.
const t = c => { try { console.log(c, (0, eval)(c)); } catch (e) { console.log(c, e.name, e.message); } };
t('var let = 1; ({ let })');
t('var let = 1; ({ let: let })');
t('({ let })');
t('var o = { let: 1 }; o.let');
t('var { let } = { let: 5 }; let');
t('({ let } = { let: 6 }); let');
t('({ yield: 1 })');
t('var yield = 3; ({ yield })');
t('({ await })');
t('var await = 2; ({ await })');
t('({ static: 1, implements: 2 })');
t('var static = 4; ({ static })');
t('({ if })');
t('({ enum })');
t('"use strict"; ({ let })');
