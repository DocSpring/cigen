// @ts-check
import { existsSync } from 'node:fs'
import { copyFile } from 'node:fs/promises'

/**
 * Serves the repository's install.sh at /install.sh. The release work owns that file; the site
 * copies it at build time so there is one installer, never a second copy in docs/public.
 * @param {URL} source the repository's install.sh
 * @returns {import("astro").AstroIntegration}
 */
export function installScript(source) {
  return {
    name: 'cigen-install-script',
    hooks: {
      'astro:build:done': async ({ dir, logger }) => {
        if (!existsSync(source)) {
          logger.warn(
            `${source.pathname} doesn't exist yet, so the site has no /install.sh`
          )
          return
        }
        await copyFile(source, new URL('install.sh', dir))
        logger.info('copied install.sh to /install.sh')
      },
    },
  }
}
