package main

import (
	"bufio"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"strings"
	"text/tabwriter"

	"golang.org/x/term"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/config"
)

const userUsage = "usage: rstorrent-web user add|passwd|remove NAME [--config PATH] [--password-stdin], or user list [--config PATH]"

func runUser(args []string, stdin io.Reader, stdout, stderr io.Writer) error {
	if len(args) == 0 {
		return errors.New(userUsage)
	}
	command := args[0]
	flags := flag.NewFlagSet("user "+command, flag.ContinueOnError)
	flags.SetOutput(stderr)
	path := flags.String("config", "", "path to config.toml")
	fromStdin := flags.Bool("password-stdin", false, "read the password from the first line of standard input")
	// Allow the name before or after the flags.
	var name string
	rest := args[1:]
	if len(rest) > 0 && !strings.HasPrefix(rest[0], "-") {
		name, rest = rest[0], rest[1:]
	}
	if err := flags.Parse(rest); err != nil {
		return err
	}
	if name == "" && flags.NArg() == 1 {
		name = flags.Arg(0)
	} else if flags.NArg() != 0 {
		return errors.New(userUsage)
	}

	cfg, err := config.Load(*path)
	if err != nil {
		return err
	}
	users, err := auth.OpenUsers(cfg.Auth.UsersFile)
	if err != nil {
		return err
	}
	switch command {
	case "list":
		if name != "" {
			return errors.New(userUsage)
		}
		list, err := users.List()
		if err != nil {
			return err
		}
		if len(list) == 0 {
			fmt.Fprintf(stdout, "No users in %s.\n", users.Path())
			return nil
		}
		table := tabwriter.NewWriter(stdout, 0, 4, 2, ' ', 0)
		fmt.Fprintln(table, "NAME\tROLE\tCREATED")
		for _, user := range list {
			fmt.Fprintf(table, "%s\t%s\t%s\n", user.Name, user.Role, user.Created.Local().Format("2006-01-02 15:04"))
		}
		return table.Flush()
	case "add", "passwd":
		if name == "" {
			return errors.New(userUsage)
		}
		password, err := readPassword(stdin, stderr, *fromStdin)
		if err != nil {
			return err
		}
		if command == "add" {
			err = users.Add(name, password)
		} else {
			err = users.SetPassword(name, password)
		}
		if err != nil {
			return err
		}
		verb := "Added"
		if command == "passwd" {
			verb = "Changed the password of"
		}
		_, err = fmt.Fprintf(stdout, "%s %s in %s.\n", verb, name, users.Path())
		return err
	case "remove":
		if name == "" {
			return errors.New(userUsage)
		}
		if err := users.Remove(name); err != nil {
			return err
		}
		_, err := fmt.Fprintf(stdout, "Removed %s. Their sessions end at once.\n", name)
		return err
	default:
		return errors.New(userUsage)
	}
}

func readPassword(stdin io.Reader, stderr io.Writer, fromStdin bool) (string, error) {
	file, isFile := stdin.(*os.File)
	if fromStdin || !isFile || !term.IsTerminal(int(file.Fd())) {
		line, err := bufio.NewReader(stdin).ReadString('\n')
		if err != nil && !(errors.Is(err, io.EOF) && line != "") {
			return "", errors.New("could not read a password from standard input")
		}
		return strings.TrimRight(line, "\r\n"), nil
	}
	fmt.Fprint(stderr, "Password: ")
	first, err := term.ReadPassword(int(file.Fd()))
	fmt.Fprintln(stderr)
	if err != nil {
		return "", err
	}
	fmt.Fprint(stderr, "Repeat it: ")
	second, err := term.ReadPassword(int(file.Fd()))
	fmt.Fprintln(stderr)
	if err != nil {
		return "", err
	}
	if string(first) != string(second) {
		return "", errors.New("the passwords don't match")
	}
	return string(first), nil
}
