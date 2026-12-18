// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Glide",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .library(name: "GlideCore", targets: ["GlideCore"]),
    ],
    targets: [
        .target(
            name: "GlideCore",
            exclude: ["README.md"],
            resources: [
                .process("Resources"),
            ]
        ),
        .testTarget(
            name: "GlideCoreTests",
            dependencies: ["GlideCore"]
        ),
    ]
)
