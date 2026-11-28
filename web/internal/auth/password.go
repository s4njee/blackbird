// Package auth signs users in to the web console: password hashes, the users
// file, sessions, CSRF tokens and login rate limiting (ADR-0010).
package auth

import (
	"crypto/rand"
	"crypto/subtle"
	"encoding/base64"
	"errors"
	"fmt"
	"runtime/debug"
	"strings"
	"sync"

	"golang.org/x/crypto/argon2"
)

// Argon2id parameters, above the OWASP minimum (19 MiB, t=2, p=1).
const (
	argonMemory  = 64 * 1024 // KiB
	argonTime    = 3
	argonThreads = 2
	argonKeyLen  = 32
	argonSaltLen = 16
)

// hashSlots bounds concurrent hashing, since each hash holds argonMemory.
var hashSlots = make(chan struct{}, 4)

// HashPassword returns a PHC-format argon2id hash.
func HashPassword(password string) (string, error) {
	salt := make([]byte, argonSaltLen)
	if _, err := rand.Read(salt); err != nil {
		return "", err
	}
	key := derive(password, salt, argonMemory, argonTime, argonThreads, argonKeyLen)
	encode := base64.RawStdEncoding.EncodeToString
	return fmt.Sprintf("$argon2id$v=%d$m=%d,t=%d,p=%d$%s$%s",
		argon2.Version, argonMemory, argonTime, argonThreads, encode(salt), encode(key)), nil
}

// VerifyPassword compares in constant time. Malformed hashes never match.
func VerifyPassword(hash, password string) bool {
	memory, iterations, threads, salt, key, err := parseHash(hash)
	if err != nil {
		return false
	}
	got := derive(password, salt, memory, iterations, threads, uint32(len(key)))
	return subtle.ConstantTimeCompare(got, key) == 1
}

func derive(password string, salt []byte, memory, iterations uint32, threads uint8, length uint32) []byte {
	hashSlots <- struct{}{}
	key := argon2.IDKey([]byte(password), salt, iterations, memory, threads, length)
	<-hashSlots
	// The 64 MiB work area is garbage now. Without this the runtime keeps it
	// (plus GC headroom) resident long after a sign-in, about 128 MiB.
	if len(hashSlots) == 0 {
		debug.FreeOSMemory()
	}
	return key
}

func parseHash(hash string) (memory, iterations uint32, threads uint8, salt, key []byte, err error) {
	parts := strings.Split(hash, "$")
	if len(parts) != 6 || parts[1] != "argon2id" {
		return 0, 0, 0, nil, nil, errors.New("not an argon2id hash")
	}
	var version int
	if _, err = fmt.Sscanf(parts[2], "v=%d", &version); err != nil || version != argon2.Version {
		return 0, 0, 0, nil, nil, errors.New("unsupported argon2 version")
	}
	if _, err = fmt.Sscanf(parts[3], "m=%d,t=%d,p=%d", &memory, &iterations, &threads); err != nil {
		return 0, 0, 0, nil, nil, errors.New("bad argon2 parameters")
	}
	if memory < 8*1024 || memory > 1024*1024 || iterations < 1 || iterations > 16 || threads < 1 {
		return 0, 0, 0, nil, nil, errors.New("argon2 parameters out of range")
	}
	if salt, err = base64.RawStdEncoding.DecodeString(parts[4]); err != nil || len(salt) < 8 {
		return 0, 0, 0, nil, nil, errors.New("bad salt")
	}
	if key, err = base64.RawStdEncoding.DecodeString(parts[5]); err != nil || len(key) < 16 || len(key) > 64 {
		return 0, 0, 0, nil, nil, errors.New("bad key")
	}
	return memory, iterations, threads, salt, key, nil
}

// dummyHash is verified when a user doesn't exist, so timing doesn't reveal it.
var dummyHash = sync.OnceValue(func() string {
	hash, err := HashPassword("rstorrent-web timing equalizer")
	if err != nil {
		panic(err)
	}
	return hash
})

func randomToken(bytes int) string {
	b := make([]byte, bytes)
	if _, err := rand.Read(b); err != nil {
		panic(err) // crypto/rand never fails on supported platforms
	}
	return base64.RawURLEncoding.EncodeToString(b)
}
