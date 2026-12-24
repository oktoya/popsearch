/// <reference types="vite/client" />

// True only in the web build (vite --mode web).
export const IS_WEB = import.meta.env.MODE === "web";
export const CLIENT_HEADER = "X-PopSearch-Client";
export const CLIENT_ID = IS_WEB ? crypto.randomUUID() : "";
