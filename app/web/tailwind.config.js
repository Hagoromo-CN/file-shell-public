/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{js,ts,jsx,tsx}'],
  theme: {
    extend: {
      colors: {
        bg: '#0f1115',
        card: '#171a21',
        'card-2': '#1e222b',
        line: '#2a2f3a',
        text: '#e8eaf0',
        muted: '#8b92a5',
        accent: '#f0b429',
        'accent-2': '#ffc94d',
        ok: '#43c98a',
        err: '#f0616d',
        warn: '#f0a829',
      },
    },
  },
  plugins: [],
}
