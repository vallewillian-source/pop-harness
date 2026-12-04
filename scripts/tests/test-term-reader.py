#!/usr/bin/env python3
import importlib.util
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
GLOSSARY = ROOT / "scripts" / "glossary-terms.py"

spec = importlib.util.spec_from_file_location("glossary_terms", GLOSSARY)
glossary = importlib.util.module_from_spec(spec)
spec.loader.exec_module(glossary)
reader = glossary.term_reader

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FAILED: {name} {detail}")


def tokens(directory, name, source):
    path = directory / name
    path.write_text(source, encoding="utf-8")
    language = "css" if name.endswith(".css") else "javascript"
    return reader.tokens(path, language)


JSX_TEXT = """\
export function Rotulo({ valor }: { valor: string }) {
    return <span className="x">Organizações e Filtrar<b>{valor}</b></span>;
}
"""

JSX_NESTED_TEXT = """\
const a = <Painel titulo="Nova">texto de produto com apóstrofo: não é código<Item aoFechar={fechar} /></Painel>;
"""

JSX_FRAGMENT = """\
const f = <>Loja aberta<Cartao rotulo={rotulo} /></>;
"""

GENERIC_ARROW = """\
const cargaInicial = <T,>(): Carga<T> => ({ carregando: true, dados: null });
const outro = () => { const valor = 1; return valor; };
"""

COMPARISON = """\
const menor = a < b;
const lista: Array<string> = [];
"""

TEMPLATE = """\
const texto = `oi ${nomeDoUsuario} ${ valor + 1 }`;
"""

QUOTED_KEY = """\
const cabecalho = { "rotulo": 1, "corpo": 2 };
"""

OBJECT_KEY = """\
const objeto = { rotulo: 1, corpo: 2 };
"""

CODE = """\
function calcular() { const valorTotal = 3; return valorTotal; }
"""

CSS_AT_RULES = """\
@media (max-width: 720px) { .poph-x { color: red; } }
@supports (display: grid) { .poph-y { display: grid; } }
@keyframes girar { from { transform: none; } }
@font-face { font-family: Fonte; }
.poph-z { margin: 0; }
"""


def main():
    print("term reader: JSX text, CSS at-rule, key and controls")
    directory = Path(tempfile.mkdtemp(prefix="term-reader-"))
    try:
        jsx = tokens(directory, "jsx.tsx", JSX_TEXT)
        check("JSX text does not become an identifier", "Organizações" not in jsx and "Filtrar" not in jsx, str(jsx))
        check("an identifier inside a JSX {expression} is still read", "valor" in jsx, str(jsx))

        nested = tokens(directory, "nested.tsx", JSX_NESTED_TEXT)
        check("JSX text after an attribute with text is skipped", "apóstrofo" not in nested and "código" not in nested, str(nested))
        check("a JSX attribute with an expression is read", "fechar" in nested, str(nested))

        fragment = tokens(directory, "fragment.tsx", JSX_FRAGMENT)
        check("text inside a <> fragment is skipped", "Loja" not in fragment and "aberta" not in fragment, str(fragment))
        check("a prop after fragment text is read", "rotulo" in fragment, str(fragment))

        arrow = tokens(directory, "generic.tsx", GENERIC_ARROW)
        check("<T,> of a generic function is not taken for JSX", "valor" in arrow and "carregando" in arrow, str(arrow))

        comparison = tokens(directory, "comparison.ts", COMPARISON)
        check("the < comparison is not JSX", "menor" in comparison and "lista" in comparison, str(comparison))

        template = tokens(directory, "template.ts", TEMPLATE)
        check("an identifier inside a template ${} is read", "nomeDoUsuario" in template and "valor" in template, str(template))

        quoted = tokens(directory, "quoted.ts", QUOTED_KEY)
        check("a quoted object key is still read (control)", "rotulo" in quoted and "corpo" in quoted, str(quoted))

        keyed = tokens(directory, "object.ts", OBJECT_KEY)
        check("an unquoted object key is still read (control)", "rotulo" in keyed and "corpo" in keyed, str(keyed))

        code = tokens(directory, "code.ts", CODE)
        check("a Portuguese identifier in code is still read (control)", "valorTotal" in code, str(code))

        css = tokens(directory, "style.css", CSS_AT_RULES)
        check("a CSS at-rule word does not become a term", not {"media", "supports", "keyframes", "face"} & set(css), str(css))
        check("a CSS class selector is still read", "poph" in css and "z" in css, str(css))
    finally:
        shutil.rmtree(directory, ignore_errors=True)
    if failures:
        print(f"\nterm reader test: FAILED ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\nterm reader test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
