// Build settings. dist.sh rewrites this file for published sites.
export const config = {
  // Folder holding ROMs, games and fonts, or '' for none.
  media: 'media/',
  // Whether that folder is the bundled set of freely released software.
  bundled: false,
  // Page to return to instead of the built-in game list.
  home: '',
  // Where the source code is published.
  source: '',
  // Folder holding LICENSE.txt, NOTICE.txt and licenses/.
  docs: 'about/',
  // Optional WebSocket endpoint for Neptune-X (ne0) Ethernet bridge.
  netWs: '',
};
