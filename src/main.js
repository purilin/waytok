import { createApp } from 'vue'
import App from './App.vue'
import { vRipple } from './ripple'
import './style.css'

const app = createApp(App)
app.directive('ripple', vRipple)
app.mount('#app')
