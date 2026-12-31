import React from 'react'

type ButtonProps = React.ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'primary' | 'ghost'
  small?: boolean
}

export const Button: React.FC<ButtonProps> = ({ variant = 'primary', small = false, className = '', children, ...props }) => {
  const base = 'btn rounded-lg px-4 py-2 text-sm font-medium transition-all duration-150 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed'
  const variants = {
    primary: 'bg-accent text-bg hover:bg-accent-2',
    ghost: 'border border-line text-text hover:bg-card-2',
  }
  const sizeClass = small ? 'text-xs px-2 py-1' : ''
  return (
    <button className={`${base} ${variants[variant as keyof typeof variants]} ${sizeClass} ${className}`} {...props}>
      {children}
    </button>
  )
}
