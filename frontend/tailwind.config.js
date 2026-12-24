import daisyui from 'daisyui';

/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      fontFamily: {
        sans: ['var(--app-font, "Plus Jakarta Sans")', 'Inter', 'system-ui', 'sans-serif'],
        mono: ['var(--app-mono, "JetBrains Mono")', 'ui-monospace', 'monospace'],
      },
    },
  },
  plugins: [daisyui],
  daisyui: {
    logs: false,
    themes: [
      {
        pookie: {
          primary: '#EE266F',
          'primary-content': '#ffffff',
          secondary: '#8B5CF6',
          'secondary-content': '#ffffff',
          accent: '#38BDF8',
          'accent-content': '#08111A',
          neutral: '#2A2D37',
          'neutral-content': '#F2F3F5',
          'base-100': '#101119',
          'base-200': '#1B1D24',
          'base-300': '#242733',
          'base-content': '#F2F3F5',
          info: '#3B82F6',
          success: '#22C55E',
          warning: '#F59E0B',
          error: '#EF4444',
          '--rounded-box': '12px',
          '--rounded-btn': '8px',
          '--rounded-badge': '999px',
          '--border-btn': '1px',
        },
      },
    ],
  },
};
