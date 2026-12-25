pluginManagement {
    repositories {
        google()
        // Try Google's mirror before Maven Central, which rate-limits (429) GitHub Actions runners.
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") }
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") }
        mavenCentral()
    }
}
rootProject.name = "metal-tv-mobile"
include(":app")
