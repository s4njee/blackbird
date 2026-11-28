package auth

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"sync"
	"time"

	"github.com/pelletier/go-toml/v2"
)

// RoleAdmin is the only role in 2.0 (Q8). Records carry it so roles can come later.
const RoleAdmin = "admin"

const (
	minPasswordLen = 8
	maxPasswordLen = 1024
)

var validName = regexp.MustCompile(`^[A-Za-z0-9._@-]{1,64}$`)

var (
	ErrUserExists  = errors.New("that user already exists")
	ErrNoSuchUser  = errors.New("no such user")
	ErrBadName     = errors.New("user names use 1–64 letters, digits and . _ @ -")
	ErrBadPassword = fmt.Errorf("passwords need %d to %d characters", minPasswordLen, maxPasswordLen)
)

type User struct {
	Name    string    `toml:"name"`
	Role    string    `toml:"role"`
	Hash    string    `toml:"hash"`
	Created time.Time `toml:"created"`
}

type usersFile struct {
	Users []User `toml:"users"`
}

// Users is the users.toml file. The CLI may change it while the server runs,
// so reads reload it when its modification time changes.
type Users struct {
	path  string
	mu    sync.Mutex
	users []User
	mtime time.Time
	size  int64
}

func OpenUsers(path string) (*Users, error) {
	u := &Users{path: path}
	if err := u.reload(); err != nil {
		return nil, err
	}
	return u, nil
}

func (u *Users) Path() string { return u.path }

func (u *Users) reload() error {
	info, err := os.Stat(u.path)
	if errors.Is(err, fs.ErrNotExist) {
		u.users, u.mtime, u.size = nil, time.Time{}, 0
		return nil
	}
	if err != nil {
		return err
	}
	if info.ModTime().Equal(u.mtime) && info.Size() == u.size && u.users != nil {
		return nil
	}
	data, err := os.ReadFile(u.path)
	if err != nil {
		return err
	}
	var file usersFile
	if err := toml.Unmarshal(data, &file); err != nil {
		return fmt.Errorf("read users file %s: %w", u.path, err)
	}
	if file.Users == nil {
		file.Users = []User{}
	}
	u.users, u.mtime, u.size = file.Users, info.ModTime(), info.Size()
	return nil
}

// List returns the users, reloading the file if it changed.
func (u *Users) List() ([]User, error) {
	u.mu.Lock()
	defer u.mu.Unlock()
	if err := u.reload(); err != nil {
		return nil, err
	}
	return slices.Clone(u.users), nil
}

func (u *Users) Lookup(name string) (User, bool, error) {
	users, err := u.List()
	if err != nil {
		return User{}, false, err
	}
	for _, user := range users {
		if user.Name == name {
			return user, true, nil
		}
	}
	return User{}, false, nil
}

func (u *Users) Add(name, password string) error {
	if !validName.MatchString(name) {
		return ErrBadName
	}
	hash, err := hashChecked(password)
	if err != nil {
		return err
	}
	return u.update(func(users []User) ([]User, error) {
		for _, user := range users {
			if user.Name == name {
				return nil, ErrUserExists
			}
		}
		return append(users, User{Name: name, Role: RoleAdmin, Hash: hash, Created: time.Now().UTC().Truncate(time.Second)}), nil
	})
}

// AddFirst creates a user only while there are none (the first-run setup).
func (u *Users) AddFirst(name, password string) error {
	if !validName.MatchString(name) {
		return ErrBadName
	}
	hash, err := hashChecked(password)
	if err != nil {
		return err
	}
	return u.update(func(users []User) ([]User, error) {
		if len(users) != 0 {
			return nil, errors.New("setup is finished; sign in instead")
		}
		return []User{{Name: name, Role: RoleAdmin, Hash: hash, Created: time.Now().UTC().Truncate(time.Second)}}, nil
	})
}

func (u *Users) SetPassword(name, password string) error {
	hash, err := hashChecked(password)
	if err != nil {
		return err
	}
	return u.update(func(users []User) ([]User, error) {
		for i := range users {
			if users[i].Name == name {
				users[i].Hash = hash
				return users, nil
			}
		}
		return nil, ErrNoSuchUser
	})
}

func (u *Users) Remove(name string) error {
	return u.update(func(users []User) ([]User, error) {
		i := slices.IndexFunc(users, func(user User) bool { return user.Name == name })
		if i < 0 {
			return nil, ErrNoSuchUser
		}
		return slices.Delete(users, i, i+1), nil
	})
}

func hashChecked(password string) (string, error) {
	if n := len([]rune(password)); n < minPasswordLen || len(password) > maxPasswordLen {
		return "", ErrBadPassword
	}
	return HashPassword(password)
}

func (u *Users) update(change func([]User) ([]User, error)) error {
	u.mu.Lock()
	defer u.mu.Unlock()
	if err := u.reload(); err != nil {
		return err
	}
	users, err := change(slices.Clone(u.users))
	if err != nil {
		return err
	}
	data, err := toml.Marshal(usersFile{Users: users})
	if err != nil {
		return err
	}
	if err := writeAtomic(u.path, data); err != nil {
		return err
	}
	u.users, u.mtime = users, time.Time{} // force the next read to stat again
	return nil
}

// writeAtomic replaces path with data, readable only by this user.
func writeAtomic(path string, data []byte) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(filepath.Dir(path), "."+filepath.Base(path)+".*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if err := tmp.Chmod(0o600); err != nil {
		tmp.Close()
		return err
	}
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), path)
}
