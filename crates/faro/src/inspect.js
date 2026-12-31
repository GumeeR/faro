// El árbol del documento para el inspector: una línea por nodo, con su profundidad, su clase y lo que dice.
(() => {
  const out = [], F = '\x1f';
  const visit = (node, depth) => {
    if (out.length > 4000) return;
    if (node.nodeType === 1) {
      const attributes = [...node.attributes].map((a) => a.name + '=' + JSON.stringify(a.value.length > 120 ? a.value.slice(0, 120) + '…' : a.value));
      const box = node.getBoundingClientRect();
      out.push([depth, 'e', node.localName, attributes.join(' '), Math.round(box.width) + ' × ' + Math.round(box.height)].join(F));
      for (const child of node.shadowRoot?.childNodes ?? []) visit(child, depth + 1);
      for (const child of node.childNodes) visit(child, depth + 1);
    } else if (node.nodeType === 3 && node.data.trim()) out.push([depth, 't', node.data.trim().slice(0, 200)].join(F));
    else if (node.nodeType === 8) out.push([depth, 'c', node.data.trim().slice(0, 200)].join(F));
  };
  visit(document.documentElement, 0);
  return out.join('\x1e');
})()
