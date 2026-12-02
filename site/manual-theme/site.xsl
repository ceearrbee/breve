<?xml version="1.0" encoding="UTF-8"?>
<!--
SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
SPDX-License-Identifier: AGPL-3.0-or-later

yelp-build html imports this to put the web site's bar, footer, stylesheet, and style switch on
each page of the manual (build-aux/site.sh). The text of the pages is help/C/, the same that F1 opens.
-->
<xsl:stylesheet xmlns:xsl="http://www.w3.org/1999/XSL/Transform" version="1.0">
  <xsl:param name="html.sidebar.left" select="'contents'"/>
  <xsl:param name="html.sidebar.right" select="'sections'"/>
  <xsl:template name="html.head.custom">
    <meta name="color-scheme" content="light dark"/>
    <meta property="og:type" content="article"/>
    <meta property="og:site_name" content="Breve"/>
    <meta property="og:image" content="https://breve.im/img/classic.png"/>
    <meta name="twitter:card" content="summary_large_image"/>
    <link rel="icon" href="../icon.svg" type="image/svg+xml"/>
    <link rel="stylesheet" href="../style.css"/>
    <link rel="stylesheet" href="manual.css"/>
    <script>try{var k=localStorage.getItem("breve-style");if(k==="dark"||k==="light")document.documentElement.dataset.theme=k}catch(e){console.info("Breve: could not read saved theme:",e.message)}</script>
  </xsl:template>
  <xsl:template name="html.top.custom">
    <a class="skip" href="#manual-main">Skip to content</a>
    <header class="bar">
      <div class="wrap">
        <a class="brand" href="../" aria-label="Breve, home"><img src="../icon.svg" alt="" width="30" height="30"/><span>Breve</span></a>
        <nav aria-label="Pages">
          <a href="../features.html">Features</a>
          <a href="../news/">News</a>
          <a href="index.html" aria-current="page">Manual</a>
        </nav>
        <button class="mode" type="button" id="mode" aria-pressed="false" aria-label="Toggle dark mode" hidden="hidden"><span class="sun" aria-hidden="true"></span></button>
        <a class="btn suggested" href="../install.html">Get Breve</a>
      </div>
    </header>
    <span id="manual-main"/>
  </xsl:template>
  <xsl:template name="html.bottom.custom">
    <footer>
      <div class="wrap">
        <span>Breve · Free software under the GNU AGPL 3.0</span>
        <a href="../news/index.xml">RSS Feed</a>
        <a href="https://github.com/ceearrbee/Breve/issues">Report a Problem</a>
        <a href="https://github.com/ceearrbee/Breve">Source Code</a>
      </div>
    </footer>
    <script src="../site.js"/>
  </xsl:template>
</xsl:stylesheet>
