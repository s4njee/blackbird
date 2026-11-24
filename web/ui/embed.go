//go:build ui_dist

package ui

import "embed"

//go:embed all:dist
var bundle embed.FS

const bundleDir = "dist"
