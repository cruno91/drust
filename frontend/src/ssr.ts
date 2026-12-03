import { createInertiaApp } from '@inertiajs/svelte';
import createServer from '@inertiajs/svelte/server';
import { render } from 'svelte/server';
import { options } from './app';

const renderPage = await createInertiaApp(options);
if (!renderPage) throw new Error('This file only runs on the server.');

createServer((page) => renderPage(page, render));
