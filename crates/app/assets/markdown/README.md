# Markdown's page assets

The app renders markdown to HTML and shows it in a Ladybird view. These files are written beside
the page when it opens.

- `mermaid.min.js`: [mermaid](https://github.com/mermaid-js/mermaid) 13.0.0, `dist/mermaid.min.js`
  from npm's `mermaid` package, under the MIT license; it bundles code under BSD, ISC and MIT
  licenses, listed in `LICENSE-mermaid`.
- `highlight.min.js`: [highlight.js](https://github.com/highlightjs/highlight.js) 11.13.0, from
  npm's `@highlightjs/cdn-assets`, under the BSD 3-Clause license in `LICENSE-highlight.js`.
- `markdown.css` and `markdown.js` are Ridgerunner's own. The page's colors are the app's theme,
  which the app sets in the page, and code's colors follow it. The fonts are the identity's, from
  `identity/fonts/`, written beside the page.

To move to a newer release, replace the files from the package and change the versions here.
