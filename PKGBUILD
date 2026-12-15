# Maintainer: rsvp-tui <performativechud@users.noreply.github.com>
pkgname=rsvp-tui
pkgver=0.1.2
pkgrel=1
pkgdesc="Speed-read any book in the terminal (RSVP)"
arch=('x86_64' 'aarch64')
url="https://github.com/performativechud/rsvp-tui"
license=('MIT')
depends=('gcc-libs')
makedepends=('cargo' 'rust')
source=("$pkgname-$pkgver.tar.gz::https://static.crates.io/crates/$pkgname/$pkgname-$pkgver.crate")
sha256sums=('SKIP')

build() {
  cd "$pkgname-$pkgver"
  cargo build --release --locked
}

package() {
  cd "$pkgname-$pkgver"
  install -Dm755 "target/release/$pkgname" "$pkgdir/usr/bin/$pkgname"
  install -Dm644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"
}
