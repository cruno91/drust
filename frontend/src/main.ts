import { createInertiaApp } from '@inertiajs/svelte';
import './app.css';
import { options } from './app';
import { firstPage, protectHistory } from './lib/sensitiveHistory';

// Before the app starts, so that the first page is covered too.
protectHistory();
createInertiaApp({ ...options, page: firstPage() });
