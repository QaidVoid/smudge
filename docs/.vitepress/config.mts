import { defineConfig } from 'vitepress'

const repo = 'https://github.com/QaidVoid/smudge'

export default defineConfig({
  title: 'Smudge',
  description:
    'A native Rust GUI library with a retained widget tree, fine-grained reactive signals and damage-tracked repainting.',
  lang: 'en-US',
  cleanUrls: true,
  lastUpdated: true,
  appearance: 'dark',

  head: [
    ['link', { rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }],
    ['meta', { name: 'theme-color', content: '#101115' }],
    ['meta', { property: 'og:type', content: 'website' }],
    ['meta', { property: 'og:title', content: 'Smudge' }],
    [
      'meta',
      {
        property: 'og:description',
        content: 'A Rust GUI library that repaints only what changed.',
      },
    ],
  ],

  markdown: {
    theme: { light: 'github-dark', dark: 'github-dark' },
  },

  themeConfig: {
    logo: '/logo.svg',

    nav: [
      { text: 'Guide', link: '/guide/introduction', activeMatch: '/guide/' },
      { text: 'Reference', link: '/reference/crates', activeMatch: '/reference/' },
      { text: 'Internals', link: '/internals/frame', activeMatch: '/internals/' },
      { text: 'API', link: 'https://docs.rs/smudge' },
    ],

    sidebar: {
      '/': [
        {
          text: 'Start',
          items: [
            { text: 'Introduction', link: '/guide/introduction' },
            { text: 'If you know immediate mode', link: '/guide/concepts' },
            { text: 'Quick start', link: '/guide/quick-start' },
          ],
        },
        {
          text: 'Building interfaces',
          items: [
            { text: 'Signals', link: '/guide/signals' },
            { text: 'Elements and layout', link: '/guide/layout' },
            { text: 'Styling and themes', link: '/guide/styling' },
            { text: 'Writing themes', link: '/guide/themes' },
            { text: 'Desktop themes', link: '/guide/desktop-themes' },
            { text: 'Widgets', link: '/guide/widgets' },
            { text: 'Data views', link: '/guide/data-views' },
            { text: 'Text and input', link: '/guide/text-and-input' },
            { text: 'Languages and formats', link: '/guide/localization' },
            { text: 'Drag and drop', link: '/guide/drag-and-drop' },
            { text: 'Docking', link: '/guide/docking' },
            { text: 'Markdown', link: '/guide/markdown' },
            { text: 'Dynamic content', link: '/guide/dynamic-content' },
          ],
        },
        {
          text: 'Recipes',
          items: [
            { text: 'A settings form', link: '/guide/recipes/settings-form' },
            { text: 'Custom drawing', link: '/guide/recipes/custom-drawing' },
            { text: 'Dialogs and menus', link: '/guide/recipes/dialogs-and-menus' },
            { text: 'Tables and trees', link: '/guide/recipes/tables-and-trees' },
            { text: 'Work off the UI thread', link: '/guide/recipes/work-off-the-ui-thread' },
          ],
        },
        {
          text: 'Running',
          items: [
            { text: 'Windows', link: '/guide/windows' },
            { text: 'Renderers', link: '/guide/rendering' },
            { text: 'On the web', link: '/guide/web' },
            { text: 'On Android', link: '/guide/android' },
            { text: 'Ads', link: '/guide/ads' },
            { text: 'Inside another program', link: '/guide/embedding' },
            { text: 'Desktop shells', link: '/guide/shells' },
            { text: 'Accessibility', link: '/guide/accessibility' },
            { text: 'Testing headless', link: '/guide/testing' },
            { text: 'Hot reload', link: '/guide/hot-reload' },
            { text: 'Devtools', link: '/guide/devtools' },
            { text: 'Shipping a small binary', link: '/guide/small-binary' },
          ],
        },
        {
          text: 'Reference',
          items: [
            { text: 'Crates', link: '/reference/crates' },
            { text: 'Cargo features', link: '/reference/features' },
            { text: 'Stylesheet language', link: '/reference/stylesheets' },
            { text: 'Style names', link: '/reference/style-names' },
            { text: 'Known limits', link: '/reference/limits' },
          ],
        },
        {
          text: 'Internals',
          items: [
            { text: 'Anatomy of a frame', link: '/internals/frame' },
            { text: 'The run loop and the window system', link: '/internals/platform' },
            { text: 'Performance', link: '/internals/performance' },
          ],
        },
      ],
    },

    socialLinks: [{ icon: 'github', link: repo }],

    editLink: {
      pattern: `${repo}/edit/main/docs/:path`,
      text: 'Edit this page',
    },

    search: { provider: 'local' },

    outline: { level: [2, 3], label: 'On this page' },

    footer: {
      message: 'Released under the MIT or Apache 2.0 license, at your option.',
    },
  },
})
