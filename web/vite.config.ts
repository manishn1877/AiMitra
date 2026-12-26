import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  // The lotus is shared with the desktop app; make sure only one React is bundled.
  resolve: { dedupe: ['react', 'react-dom'] },
})
