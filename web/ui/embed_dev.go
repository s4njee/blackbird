//go:build !ui_dist

package ui

import "embed"

//go:embed dev/index.html
var bundle embed.FS

const bundleDir = "dev"
